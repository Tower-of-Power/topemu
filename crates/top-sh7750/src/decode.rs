// SPDX-License-Identifier: MPL-2.0
//! SH-4 instruction encodings as a data table, and the decoder built from it.
//!
//! # Overview
//!
//! **Official · \[1] instruction set summary tables and the individual
//! instruction descriptions; high unless stated.** Every instruction is one
//! 16-bit word. Patterns below are hexadecimal nibbles, most significant
//! first; `n` and `m` are register numbers, `i` an immediate, `d` a
//! displacement. [`ENTRIES`] lists each encoding once as (pattern, mask);
//! the table builder asserts at compile time that no two entries overlap, so
//! the order of the list carries no meaning. Any word no entry matches is
//! undefined and decodes to [`Op::Illegal`].
//!
//! The table names encodings, not precision: the FPU arithmetic forms act on
//! single or double operands according to FPSCR.PR at execution time, and the
//! FMOV forms move 32 or 64 bits according to FPSCR.SZ.
//!
//! # Encoding map
//!
//! Integer forms shared with the SH-2 (same encodings as
//! `top-sh7604::decode`):
//!
//! | Pattern | Instruction |
//! |---|---|
//! | Enii / 9ndd / Dndd / 6nm3 | MOV #imm / MOV.W @(disp,PC) / MOV.L @(disp,PC) / MOV Rm,Rn |
//! | 2nm0–2 / 6nm0–2 | MOV.B/W/L Rm,@Rn / @Rm,Rn |
//! | 2nm4–6 / 6nm4–6 | MOV.B/W/L Rm,@−Rn / @Rm+,Rn |
//! | 80nd 81nd 1nmd / 84md 85md 5nmd | MOV.B/W/L to and from @(disp,Rn) |
//! | 0nm4–6 / 0nmC–E | MOV.B/W/L to and from @(R0,Rn) |
//! | C0dd–C2dd / C4dd–C6dd / C7dd | MOV.B/W/L to and from @(disp,GBR) / MOVA |
//! | 0n29 6nm8 6nm9 2nmD | MOVT, SWAP.B, SWAP.W, XTRCT |
//! | 3nmC 7nii 3nmE 3nmF | ADD, ADD #imm, ADDC, ADDV |
//! | 88ii 3nm0 3nm2 3nm3 3nm6 3nm7 4n11 4n15 2nmC | CMP/EQ #imm, EQ, HS, GE, HI, GT, PZ, PL, STR |
//! | 3nm4 2nm7 0019 | DIV1, DIV0S, DIV0U |
//! | 3nmD 3nm5 0nm7 2nmF 2nmE 0nmF 4nmF | DMULS.L, DMULU.L, MUL.L, MULS.W, MULU.W, MAC.L, MAC.W |
//! | 4n10 6nmE 6nmF 6nmC 6nmD 6nmB 6nmA | DT, EXTS.B, EXTS.W, EXTU.B, EXTU.W, NEG, NEGC |
//! | 3nm8 3nmA 3nmB | SUB, SUBC, SUBV |
//! | 2nm9 C9ii CDii / 2nmB CBii CFii / 2nmA CAii CEii / 2nm8 C8ii CCii | AND / OR / XOR / TST (register, #imm, byte at @(R0,GBR)) |
//! | 6nm7 4n1B | NOT, TAS.B |
//! | 4n04 4n05 4n24 4n25 | ROTL, ROTR, ROTCL, ROTCR |
//! | 4n20 4n21 4n00 4n01 | SHAL, SHAR, SHLL, SHLR |
//! | 4n08 4n09 4n18 4n19 4n28 4n29 | SHLL2, SHLR2, SHLL8, SHLR8, SHLL16, SHLR16 |
//! | 8Bdd 8Fdd 89dd 8Ddd | BF, BF/S, BT, BT/S |
//! | Addd 0n23 Bddd 0n03 4n2B 4n0B 000B | BRA, BRAF, BSR, BSRF, JMP, JSR, RTS |
//! | 0028 0008 0018 0009 001B 002B C3ii | CLRMAC, CLRT, SETT, NOP, SLEEP, RTE, TRAPA |
//! | 4m0E 4m1E 4m2E / 4m07 4m17 4m27 | LDC / LDC.L to SR, GBR, VBR |
//! | 0n02 0n12 0n22 / 4n03 4n13 4n23 | STC / STC.L from SR, GBR, VBR |
//! | 4m0A 4m1A 4m2A / 4m06 4m16 4m26 | LDS / LDS.L to MACH, MACL, PR |
//! | 0n0A 0n1A 0n2A / 4n02 4n12 4n22 | STS / STS.L from MACH, MACL, PR |
//!
//! Integer and system forms the SH-2 does not have:
//!
//! | Pattern | Instruction |
//! |---|---|
//! | 4nmC 4nmD | SHAD, SHLD (dynamic shifts) |
//! | 0nC3 0n83 0n93 0nA3 0nB3 | MOVCA.L R0,@Rn, PREF @Rn, OCBI, OCBP, OCBWB |
//! | 0048 0058 0038 | CLRS, SETS, LDTLB |
//! | 4m3E 4m4E 4mFA / 4m37 4m47 4mF6 | LDC / LDC.L to SSR, SPC, DBR |
//! | 4m(1bbb)E / 4m(1bbb)7 | LDC / LDC.L to `Rb_BANK` |
//! | 0n32 0n42 0n3A 0nFA / 4n33 4n43 4n32 4nF2 | STC / STC.L from SSR, SPC, SGR, DBR |
//! | 0n(1bbb)2 / 4n(1bbb)3 | STC / STC.L from `Rb_BANK` |
//!
//! FPU forms:
//!
//! | Pattern | Instruction |
//! |---|---|
//! | Fn8D Fn9D | FLDI0, FLDI1 |
//! | FnmC | FMOV register to register |
//! | Fnm8 Fnm6 Fnm9 | FMOV load: @Rm, @(R0,Rm), @Rm+ |
//! | FnmA FnmB Fnm7 | FMOV store: @Rn, @−Rn, @(R0,Rn) |
//! | Fm1D Fn0D | FLDS FRm,FPUL / FSTS FPUL,FRn |
//! | Fn5D Fn4D Fn6D | FABS, FNEG, FSQRT |
//! | Fnm0 Fnm1 Fnm2 Fnm3 | FADD, FSUB, FMUL, FDIV |
//! | Fnm4 Fnm5 | FCMP/EQ, FCMP/GT |
//! | FnmE | FMAC FR0,FRm,FRn |
//! | Fn2D Fm3D | FLOAT FPUL,FRn / FTRC FRm,FPUL |
//! | Fn(nnn0)AD Fm(mmm0)BD | FCNVSD FPUL,DRn / FCNVDS DRm,FPUL |
//! | F(nnmm)ED | FIPR FVm,FVn |
//! | F(nn01)FD | FTRV XMTRX,FVn |
//! | F(nnn0)FD | FSCA FPUL,DRn |
//! | Fn7D | FSRRA FRn |
//! | F3FD FBFD | FSCHG, FRCHG |
//! | 4m6A 4m5A / 4m66 4m56 | LDS / LDS.L to FPSCR, FPUL |
//! | 0n6A 0n5A / 4n62 4n52 | STS / STS.L from FPSCR, FPUL |
//!
//! # Behaviour and quirks
//!
//! 1. **Privileged forms.** LDC and LDC.L to SR, VBR, SSR, SPC, DBR and
//!    `Rb_BANK`; STC and STC.L from SR, VBR, SSR, SPC, SGR, DBR and
//!    `Rb_BANK`; LDTLB, RTE and SLEEP. In user mode they raise the general
//!    illegal instruction exception (slot illegal in a delay slot). The GBR
//!    forms are not privileged. Flag [`flag::PRIVILEGED`].
//! 2. **Slot-illegal forms.** JMP, JSR, BRA, BRAF, BSR, BSRF, RTS, RTE, BT,
//!    BF, BT/S, BF/S, TRAPA, LDC and LDC.L to SR, MOV.W and MOV.L
//!    @(disp,PC), and MOVA. Flag [`flag::SLOT_ILLEGAL`]. (**high** for the
//!    branch and SR forms; **medium** for the PC-relative forms being
//!    exceptions on this part rather than merely unsupported use.)
//! 3. **FPU forms** raise FPU disable when SR.FD is set: every defined `F`
//!    word and the FPSCR/FPUL forms of LDS/STS. Flag [`flag::FPU`]. What an
//!    undefined `F` word does with FD set is U-5202.
//! 4. **Delayed branches.** BRA, BSR, BRAF, BSRF, JMP, JSR, RTS and RTE
//!    always execute the following instruction first; BT/S and BF/S do so
//!    when taken, and also execute it (as the ordinary next instruction)
//!    when not taken. Flag [`flag::DELAYED`].
//! 5. **Double precision register fields.** With FPSCR.PR set the manual
//!    defines the arithmetic forms only for even register numbers; FMOV with
//!    FPSCR.SZ set uses the low bit of the field to choose XD over DR. The
//!    table accepts every register number for those shared encodings and the
//!    execution engine must apply the rule. FCNVSD, FCNVDS and FSCA are
//!    listed with the even-register mask the manual gives; the odd forms are
//!    undefined (U-5202).
//! 6. **FSCA and FSRRA** are taken from later SH-4 documentation
//!    (**medium**, crate root quirk 9, U-5201).
//! 7. **Cycle counts.** [`Entry::issue`] is zero for every entry: the
//!    execution-cycle table of \[1] is not transcribed yet. Zero means "not
//!    known here", never "free".
//!
//! # Known unknowns
//!
//! - U-5201, U-5202 (crate root).
//!
//! # References
//!
//! See the crate root header: \[1] SH-4 Software Manual, instruction set
//! summary (tables by function and by instruction code), individual
//! instruction descriptions, and the notes on slot illegal instructions in
//! the exception handling chapter.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]

/// One architectural instruction form. Operands are extracted from the word
/// with the helper functions of this module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Op {
    Illegal,
    // Data transfer.
    MovImm,
    MovPcW,
    MovPcL,
    Mov,
    StoreB,
    StoreW,
    StoreL,
    LoadB,
    LoadW,
    LoadL,
    PushB,
    PushW,
    PushL,
    PopB,
    PopW,
    PopL,
    StoreDispB,
    StoreDispW,
    StoreDispL,
    LoadDispB,
    LoadDispW,
    LoadDispL,
    StoreIndexB,
    StoreIndexW,
    StoreIndexL,
    LoadIndexB,
    LoadIndexW,
    LoadIndexL,
    StoreGbrB,
    StoreGbrW,
    StoreGbrL,
    LoadGbrB,
    LoadGbrW,
    LoadGbrL,
    Mova,
    Movt,
    SwapB,
    SwapW,
    Xtrct,
    MovcaL,
    Pref,
    Ocbi,
    Ocbp,
    Ocbwb,
    // Arithmetic.
    Add,
    AddImm,
    Addc,
    Addv,
    CmpEqImm,
    CmpEq,
    CmpHs,
    CmpGe,
    CmpHi,
    CmpGt,
    CmpPz,
    CmpPl,
    CmpStr,
    Div1,
    Div0s,
    Div0u,
    DmulsL,
    DmuluL,
    Dt,
    ExtsB,
    ExtsW,
    ExtuB,
    ExtuW,
    MacL,
    MacW,
    MulL,
    MulsW,
    MuluW,
    Neg,
    Negc,
    Sub,
    Subc,
    Subv,
    // Logic.
    And,
    AndImm,
    AndByte,
    Not,
    Or,
    OrImm,
    OrByte,
    TasB,
    Tst,
    TstImm,
    TstByte,
    Xor,
    XorImm,
    XorByte,
    // Shifts.
    Rotl,
    Rotr,
    Rotcl,
    Rotcr,
    Shad,
    Shld,
    Shal,
    Shar,
    Shll,
    Shlr,
    Shll2,
    Shlr2,
    Shll8,
    Shlr8,
    Shll16,
    Shlr16,
    // Branches.
    Bf,
    Bfs,
    Bt,
    Bts,
    Bra,
    Braf,
    Bsr,
    Bsrf,
    Jmp,
    Jsr,
    Rts,
    // System control.
    Clrmac,
    Clrs,
    Clrt,
    LdcSr,
    LdcGbr,
    LdcVbr,
    LdcSsr,
    LdcSpc,
    LdcDbr,
    LdcBank,
    LdcLSr,
    LdcLGbr,
    LdcLVbr,
    LdcLSsr,
    LdcLSpc,
    LdcLDbr,
    LdcLBank,
    LdsMach,
    LdsMacl,
    LdsPr,
    LdsLMach,
    LdsLMacl,
    LdsLPr,
    Ldtlb,
    Nop,
    Rte,
    Sets,
    Sett,
    Sleep,
    StcSr,
    StcGbr,
    StcVbr,
    StcSsr,
    StcSpc,
    StcSgr,
    StcDbr,
    StcBank,
    StcLSr,
    StcLGbr,
    StcLVbr,
    StcLSsr,
    StcLSpc,
    StcLSgr,
    StcLDbr,
    StcLBank,
    StsMach,
    StsMacl,
    StsPr,
    StsLMach,
    StsLMacl,
    StsLPr,
    Trapa,
    // FPU.
    Fldi0,
    Fldi1,
    Fmov,
    FmovLoad,
    FmovLoadIndex,
    FmovPop,
    FmovStore,
    FmovPush,
    FmovStoreIndex,
    Flds,
    Fsts,
    Fabs,
    Fneg,
    Fsqrt,
    Fadd,
    Fsub,
    Fmul,
    Fdiv,
    FcmpEq,
    FcmpGt,
    Fmac,
    Float,
    Ftrc,
    Fcnvsd,
    Fcnvds,
    Fipr,
    Ftrv,
    Fsca,
    Fsrra,
    Fschg,
    Frchg,
    LdsFpscr,
    LdsFpul,
    LdsLFpscr,
    LdsLFpul,
    StsFpscr,
    StsFpul,
    StsLFpscr,
    StsLFpul,
}

/// Property bits of an [`Entry`].
pub mod flag {
    /// Privileged: illegal instruction in user mode (quirk 1).
    pub const PRIVILEGED: u8 = 1 << 0;
    /// Raises FPU disable when SR.FD is set (quirk 3).
    pub const FPU: u8 = 1 << 1;
    /// Has a delay slot (quirk 4).
    pub const DELAYED: u8 = 1 << 2;
    /// Slot illegal instruction when placed in a delay slot (quirk 2).
    pub const SLOT_ILLEGAL: u8 = 1 << 3;
    /// Conditional branch on T.
    pub const CONDITIONAL: u8 = 1 << 4;
    /// Uses a data address: reads or writes data memory, or operates on the
    /// operand cache block of that address (OCBI, OCBP, OCBWB). These forms
    /// can raise the data address and data TLB exceptions.
    pub const MEMORY: u8 = 1 << 5;
}

/// One row of the decode table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    /// Fixed bits of the word.
    pub pattern: u16,
    /// Which bits are fixed.
    pub mask: u16,
    pub op: Op,
    /// Bits of [`flag`].
    pub flags: u8,
    /// Issue rate in core clock cycles; zero when not transcribed (quirk 7).
    pub issue: u8,
}

const fn e(pattern: u16, mask: u16, op: Op, flags: u8) -> Entry {
    Entry {
        pattern,
        mask,
        op,
        flags,
        issue: 0,
    }
}

const P: u8 = flag::PRIVILEGED;
const F: u8 = flag::FPU;
const D: u8 = flag::DELAYED;
const X: u8 = flag::SLOT_ILLEGAL;
const C: u8 = flag::CONDITIONAL;
const M: u8 = flag::MEMORY;

/// Every defined encoding, once. Grouped as in the module header.
pub const ENTRIES: &[Entry] = &[
    // Data transfer.
    e(0xE000, 0xF000, Op::MovImm, 0),
    e(0x9000, 0xF000, Op::MovPcW, M | X),
    e(0xD000, 0xF000, Op::MovPcL, M | X),
    e(0x6003, 0xF00F, Op::Mov, 0),
    e(0x2000, 0xF00F, Op::StoreB, M),
    e(0x2001, 0xF00F, Op::StoreW, M),
    e(0x2002, 0xF00F, Op::StoreL, M),
    e(0x6000, 0xF00F, Op::LoadB, M),
    e(0x6001, 0xF00F, Op::LoadW, M),
    e(0x6002, 0xF00F, Op::LoadL, M),
    e(0x2004, 0xF00F, Op::PushB, M),
    e(0x2005, 0xF00F, Op::PushW, M),
    e(0x2006, 0xF00F, Op::PushL, M),
    e(0x6004, 0xF00F, Op::PopB, M),
    e(0x6005, 0xF00F, Op::PopW, M),
    e(0x6006, 0xF00F, Op::PopL, M),
    e(0x8000, 0xFF00, Op::StoreDispB, M),
    e(0x8100, 0xFF00, Op::StoreDispW, M),
    e(0x1000, 0xF000, Op::StoreDispL, M),
    e(0x8400, 0xFF00, Op::LoadDispB, M),
    e(0x8500, 0xFF00, Op::LoadDispW, M),
    e(0x5000, 0xF000, Op::LoadDispL, M),
    e(0x0004, 0xF00F, Op::StoreIndexB, M),
    e(0x0005, 0xF00F, Op::StoreIndexW, M),
    e(0x0006, 0xF00F, Op::StoreIndexL, M),
    e(0x000C, 0xF00F, Op::LoadIndexB, M),
    e(0x000D, 0xF00F, Op::LoadIndexW, M),
    e(0x000E, 0xF00F, Op::LoadIndexL, M),
    e(0xC000, 0xFF00, Op::StoreGbrB, M),
    e(0xC100, 0xFF00, Op::StoreGbrW, M),
    e(0xC200, 0xFF00, Op::StoreGbrL, M),
    e(0xC400, 0xFF00, Op::LoadGbrB, M),
    e(0xC500, 0xFF00, Op::LoadGbrW, M),
    e(0xC600, 0xFF00, Op::LoadGbrL, M),
    e(0xC700, 0xFF00, Op::Mova, X),
    e(0x0029, 0xF0FF, Op::Movt, 0),
    e(0x6008, 0xF00F, Op::SwapB, 0),
    e(0x6009, 0xF00F, Op::SwapW, 0),
    e(0x200D, 0xF00F, Op::Xtrct, 0),
    e(0x00C3, 0xF0FF, Op::MovcaL, M),
    e(0x0083, 0xF0FF, Op::Pref, M),
    e(0x0093, 0xF0FF, Op::Ocbi, M),
    e(0x00A3, 0xF0FF, Op::Ocbp, M),
    e(0x00B3, 0xF0FF, Op::Ocbwb, M),
    // Arithmetic.
    e(0x300C, 0xF00F, Op::Add, 0),
    e(0x7000, 0xF000, Op::AddImm, 0),
    e(0x300E, 0xF00F, Op::Addc, 0),
    e(0x300F, 0xF00F, Op::Addv, 0),
    e(0x8800, 0xFF00, Op::CmpEqImm, 0),
    e(0x3000, 0xF00F, Op::CmpEq, 0),
    e(0x3002, 0xF00F, Op::CmpHs, 0),
    e(0x3003, 0xF00F, Op::CmpGe, 0),
    e(0x3006, 0xF00F, Op::CmpHi, 0),
    e(0x3007, 0xF00F, Op::CmpGt, 0),
    e(0x4011, 0xF0FF, Op::CmpPz, 0),
    e(0x4015, 0xF0FF, Op::CmpPl, 0),
    e(0x200C, 0xF00F, Op::CmpStr, 0),
    e(0x3004, 0xF00F, Op::Div1, 0),
    e(0x2007, 0xF00F, Op::Div0s, 0),
    e(0x0019, 0xFFFF, Op::Div0u, 0),
    e(0x300D, 0xF00F, Op::DmulsL, 0),
    e(0x3005, 0xF00F, Op::DmuluL, 0),
    e(0x4010, 0xF0FF, Op::Dt, 0),
    e(0x600E, 0xF00F, Op::ExtsB, 0),
    e(0x600F, 0xF00F, Op::ExtsW, 0),
    e(0x600C, 0xF00F, Op::ExtuB, 0),
    e(0x600D, 0xF00F, Op::ExtuW, 0),
    e(0x000F, 0xF00F, Op::MacL, M),
    e(0x400F, 0xF00F, Op::MacW, M),
    e(0x0007, 0xF00F, Op::MulL, 0),
    e(0x200F, 0xF00F, Op::MulsW, 0),
    e(0x200E, 0xF00F, Op::MuluW, 0),
    e(0x600B, 0xF00F, Op::Neg, 0),
    e(0x600A, 0xF00F, Op::Negc, 0),
    e(0x3008, 0xF00F, Op::Sub, 0),
    e(0x300A, 0xF00F, Op::Subc, 0),
    e(0x300B, 0xF00F, Op::Subv, 0),
    // Logic.
    e(0x2009, 0xF00F, Op::And, 0),
    e(0xC900, 0xFF00, Op::AndImm, 0),
    e(0xCD00, 0xFF00, Op::AndByte, M),
    e(0x6007, 0xF00F, Op::Not, 0),
    e(0x200B, 0xF00F, Op::Or, 0),
    e(0xCB00, 0xFF00, Op::OrImm, 0),
    e(0xCF00, 0xFF00, Op::OrByte, M),
    e(0x401B, 0xF0FF, Op::TasB, M),
    e(0x2008, 0xF00F, Op::Tst, 0),
    e(0xC800, 0xFF00, Op::TstImm, 0),
    e(0xCC00, 0xFF00, Op::TstByte, M),
    e(0x200A, 0xF00F, Op::Xor, 0),
    e(0xCA00, 0xFF00, Op::XorImm, 0),
    e(0xCE00, 0xFF00, Op::XorByte, M),
    // Shifts.
    e(0x4004, 0xF0FF, Op::Rotl, 0),
    e(0x4005, 0xF0FF, Op::Rotr, 0),
    e(0x4024, 0xF0FF, Op::Rotcl, 0),
    e(0x4025, 0xF0FF, Op::Rotcr, 0),
    e(0x400C, 0xF00F, Op::Shad, 0),
    e(0x400D, 0xF00F, Op::Shld, 0),
    e(0x4020, 0xF0FF, Op::Shal, 0),
    e(0x4021, 0xF0FF, Op::Shar, 0),
    e(0x4000, 0xF0FF, Op::Shll, 0),
    e(0x4001, 0xF0FF, Op::Shlr, 0),
    e(0x4008, 0xF0FF, Op::Shll2, 0),
    e(0x4009, 0xF0FF, Op::Shlr2, 0),
    e(0x4018, 0xF0FF, Op::Shll8, 0),
    e(0x4019, 0xF0FF, Op::Shlr8, 0),
    e(0x4028, 0xF0FF, Op::Shll16, 0),
    e(0x4029, 0xF0FF, Op::Shlr16, 0),
    // Branches.
    e(0x8B00, 0xFF00, Op::Bf, C | X),
    e(0x8F00, 0xFF00, Op::Bfs, C | D | X),
    e(0x8900, 0xFF00, Op::Bt, C | X),
    e(0x8D00, 0xFF00, Op::Bts, C | D | X),
    e(0xA000, 0xF000, Op::Bra, D | X),
    e(0x0023, 0xF0FF, Op::Braf, D | X),
    e(0xB000, 0xF000, Op::Bsr, D | X),
    e(0x0003, 0xF0FF, Op::Bsrf, D | X),
    e(0x402B, 0xF0FF, Op::Jmp, D | X),
    e(0x400B, 0xF0FF, Op::Jsr, D | X),
    e(0x000B, 0xFFFF, Op::Rts, D | X),
    // System control.
    e(0x0028, 0xFFFF, Op::Clrmac, 0),
    e(0x0048, 0xFFFF, Op::Clrs, 0),
    e(0x0008, 0xFFFF, Op::Clrt, 0),
    e(0x400E, 0xF0FF, Op::LdcSr, P | X),
    e(0x401E, 0xF0FF, Op::LdcGbr, 0),
    e(0x402E, 0xF0FF, Op::LdcVbr, P),
    e(0x403E, 0xF0FF, Op::LdcSsr, P),
    e(0x404E, 0xF0FF, Op::LdcSpc, P),
    e(0x40FA, 0xF0FF, Op::LdcDbr, P),
    e(0x408E, 0xF08F, Op::LdcBank, P),
    e(0x4007, 0xF0FF, Op::LdcLSr, P | X | M),
    e(0x4017, 0xF0FF, Op::LdcLGbr, M),
    e(0x4027, 0xF0FF, Op::LdcLVbr, P | M),
    e(0x4037, 0xF0FF, Op::LdcLSsr, P | M),
    e(0x4047, 0xF0FF, Op::LdcLSpc, P | M),
    e(0x40F6, 0xF0FF, Op::LdcLDbr, P | M),
    e(0x4087, 0xF08F, Op::LdcLBank, P | M),
    e(0x400A, 0xF0FF, Op::LdsMach, 0),
    e(0x401A, 0xF0FF, Op::LdsMacl, 0),
    e(0x402A, 0xF0FF, Op::LdsPr, 0),
    e(0x4006, 0xF0FF, Op::LdsLMach, M),
    e(0x4016, 0xF0FF, Op::LdsLMacl, M),
    e(0x4026, 0xF0FF, Op::LdsLPr, M),
    e(0x0038, 0xFFFF, Op::Ldtlb, P),
    e(0x0009, 0xFFFF, Op::Nop, 0),
    e(0x002B, 0xFFFF, Op::Rte, P | D | X),
    e(0x0058, 0xFFFF, Op::Sets, 0),
    e(0x0018, 0xFFFF, Op::Sett, 0),
    e(0x001B, 0xFFFF, Op::Sleep, P),
    e(0x0002, 0xF0FF, Op::StcSr, P),
    e(0x0012, 0xF0FF, Op::StcGbr, 0),
    e(0x0022, 0xF0FF, Op::StcVbr, P),
    e(0x0032, 0xF0FF, Op::StcSsr, P),
    e(0x0042, 0xF0FF, Op::StcSpc, P),
    e(0x003A, 0xF0FF, Op::StcSgr, P),
    e(0x00FA, 0xF0FF, Op::StcDbr, P),
    e(0x0082, 0xF08F, Op::StcBank, P),
    e(0x4003, 0xF0FF, Op::StcLSr, P | M),
    e(0x4013, 0xF0FF, Op::StcLGbr, M),
    e(0x4023, 0xF0FF, Op::StcLVbr, P | M),
    e(0x4033, 0xF0FF, Op::StcLSsr, P | M),
    e(0x4043, 0xF0FF, Op::StcLSpc, P | M),
    e(0x4032, 0xF0FF, Op::StcLSgr, P | M),
    e(0x40F2, 0xF0FF, Op::StcLDbr, P | M),
    e(0x4083, 0xF08F, Op::StcLBank, P | M),
    e(0x000A, 0xF0FF, Op::StsMach, 0),
    e(0x001A, 0xF0FF, Op::StsMacl, 0),
    e(0x002A, 0xF0FF, Op::StsPr, 0),
    e(0x4002, 0xF0FF, Op::StsLMach, M),
    e(0x4012, 0xF0FF, Op::StsLMacl, M),
    e(0x4022, 0xF0FF, Op::StsLPr, M),
    e(0xC300, 0xFF00, Op::Trapa, X),
    // FPU.
    e(0xF08D, 0xF0FF, Op::Fldi0, F),
    e(0xF09D, 0xF0FF, Op::Fldi1, F),
    e(0xF00C, 0xF00F, Op::Fmov, F),
    e(0xF008, 0xF00F, Op::FmovLoad, F | M),
    e(0xF006, 0xF00F, Op::FmovLoadIndex, F | M),
    e(0xF009, 0xF00F, Op::FmovPop, F | M),
    e(0xF00A, 0xF00F, Op::FmovStore, F | M),
    e(0xF00B, 0xF00F, Op::FmovPush, F | M),
    e(0xF007, 0xF00F, Op::FmovStoreIndex, F | M),
    e(0xF01D, 0xF0FF, Op::Flds, F),
    e(0xF00D, 0xF0FF, Op::Fsts, F),
    e(0xF05D, 0xF0FF, Op::Fabs, F),
    e(0xF04D, 0xF0FF, Op::Fneg, F),
    e(0xF06D, 0xF0FF, Op::Fsqrt, F),
    e(0xF000, 0xF00F, Op::Fadd, F),
    e(0xF001, 0xF00F, Op::Fsub, F),
    e(0xF002, 0xF00F, Op::Fmul, F),
    e(0xF003, 0xF00F, Op::Fdiv, F),
    e(0xF004, 0xF00F, Op::FcmpEq, F),
    e(0xF005, 0xF00F, Op::FcmpGt, F),
    e(0xF00E, 0xF00F, Op::Fmac, F),
    e(0xF02D, 0xF0FF, Op::Float, F),
    e(0xF03D, 0xF0FF, Op::Ftrc, F),
    e(0xF0AD, 0xF1FF, Op::Fcnvsd, F),
    e(0xF0BD, 0xF1FF, Op::Fcnvds, F),
    e(0xF0ED, 0xF0FF, Op::Fipr, F),
    e(0xF1FD, 0xF3FF, Op::Ftrv, F),
    e(0xF0FD, 0xF1FF, Op::Fsca, F),
    e(0xF07D, 0xF0FF, Op::Fsrra, F),
    e(0xF3FD, 0xFFFF, Op::Fschg, F),
    e(0xFBFD, 0xFFFF, Op::Frchg, F),
    e(0x406A, 0xF0FF, Op::LdsFpscr, F),
    e(0x405A, 0xF0FF, Op::LdsFpul, F),
    e(0x4066, 0xF0FF, Op::LdsLFpscr, F | M),
    e(0x4056, 0xF0FF, Op::LdsLFpul, F | M),
    e(0x006A, 0xF0FF, Op::StsFpscr, F),
    e(0x005A, 0xF0FF, Op::StsFpul, F),
    e(0x4062, 0xF0FF, Op::StsLFpscr, F | M),
    e(0x4052, 0xF0FF, Op::StsLFpul, F | M),
];

/// Index into [`ENTRIES`] plus one for every word; zero is undefined.
#[allow(clippy::large_stack_arrays)] // Built during constant evaluation.
const fn table() -> [u16; 65536] {
    let mut words = [0_u16; 65536];
    let mut i = 0;
    while i < ENTRIES.len() {
        let entry = ENTRIES[i];
        // A pattern bit outside the mask would never match.
        assert!(entry.pattern & !entry.mask == 0);
        let free = !entry.mask;
        let mut sub = 0_u16;
        loop {
            let word = (entry.pattern | sub) as usize;
            // Two entries claim the same word: the table is wrong.
            assert!(words[word] == 0);
            words[word] = (i + 1) as u16;
            if sub == free {
                break;
            }
            // Next subset of the free bits.
            sub = sub.wrapping_sub(free) & free;
        }
        i += 1;
    }
    words
}
static TABLE: [u16; 65536] = table();

/// The table row of a word, or `None` for an undefined word.
#[inline]
#[must_use]
pub fn lookup(word: u16) -> Option<&'static Entry> {
    match TABLE[word as usize] {
        0 => None,
        index => Some(&ENTRIES[index as usize - 1]),
    }
}

/// The instruction form of a word; undefined words give [`Op::Illegal`].
#[inline]
#[must_use]
pub fn decode(word: u16) -> Op {
    match lookup(word) {
        Some(entry) => entry.op,
        None => Op::Illegal,
    }
}

/// Register field `n`, bits 11:8.
#[inline]
#[must_use]
pub const fn n(word: u16) -> usize {
    ((word >> 8) & 0xF) as usize
}

/// Register field `m`, bits 7:4.
#[inline]
#[must_use]
pub const fn m(word: u16) -> usize {
    ((word >> 4) & 0xF) as usize
}

/// Bank register number of the `Rb_BANK` forms, bits 6:4.
#[inline]
#[must_use]
pub const fn bank(word: u16) -> usize {
    ((word >> 4) & 0x7) as usize
}

/// Zero-extended 8-bit immediate or displacement.
#[inline]
#[must_use]
pub const fn imm8(word: u16) -> u32 {
    (word & 0xFF) as u32
}

/// Sign-extended 8-bit immediate or branch displacement.
#[inline]
#[must_use]
pub const fn simm8(word: u16) -> i32 {
    word as u8 as i8 as i32
}

/// Sign-extended 12-bit branch displacement (BRA, BSR), before scaling.
#[inline]
#[must_use]
pub const fn simm12(word: u16) -> i32 {
    ((word as i32) << 20) >> 20
}

/// Zero-extended 4-bit displacement, before scaling.
#[inline]
#[must_use]
pub const fn disp4(word: u16) -> u32 {
    (word & 0xF) as u32
}

/// Vector register number `FVn` of FIPR and FTRV, bits 11:10 (FV0, FV4, FV8,
/// FV12 are numbers 0 to 3; the first register of the vector is four times
/// the number).
#[inline]
#[must_use]
pub const fn fv_n(word: u16) -> usize {
    ((word >> 10) & 0x3) as usize
}

/// Vector register number `FVm` of FIPR, bits 9:8.
#[inline]
#[must_use]
pub const fn fv_m(word: u16) -> usize {
    ((word >> 8) & 0x3) as usize
}

/// Double register number (0–7) from the `n` field, bits 11:9.
#[inline]
#[must_use]
pub const fn dr_n(word: u16) -> usize {
    ((word >> 9) & 0x7) as usize
}

/// Double register number (0–7) from the `m` field, bits 7:5.
#[inline]
#[must_use]
pub const fn dr_m(word: u16) -> usize {
    ((word >> 5) & 0x7) as usize
}

/// Target of BT, BF, BT/S, BF/S at address `pc`: `pc + 4 + disp × 2`.
#[inline]
#[must_use]
pub const fn branch8_target(pc: u32, word: u16) -> u32 {
    pc.wrapping_add(4).wrapping_add((simm8(word) << 1) as u32)
}

/// Target of BRA and BSR at address `pc`: `pc + 4 + disp × 2`.
#[inline]
#[must_use]
pub const fn branch12_target(pc: u32, word: u16) -> u32 {
    pc.wrapping_add(4).wrapping_add((simm12(word) << 1) as u32)
}

/// Effective address of MOV.L @(disp,PC) and MOVA at address `pc`:
/// `(pc & !3) + 4 + disp × 4`.
#[inline]
#[must_use]
pub const fn pc_relative_long(pc: u32, word: u16) -> u32 {
    (pc & !3).wrapping_add(4).wrapping_add(imm8(word) << 2)
}

/// Effective address of MOV.W @(disp,PC) at address `pc`: `pc + 4 + disp × 2`.
#[inline]
#[must_use]
pub const fn pc_relative_word(pc: u32, word: u16) -> u32 {
    pc.wrapping_add(4).wrapping_add(imm8(word) << 1)
}

// SPDX-License-Identifier: MPL-2.0
//! SH-4 disassembly in the syntax of the manufacturer's manual, lower case.
//!
//! # Behaviour
//!
//! 1. **The FPU mode changes the text.** The same word is FADD on single or
//!    double registers according to FPSCR.PR, and FMOV moves 32 or 64 bits
//!    according to FPSCR.SZ (crate root, quirk 3). [`FpuMode`] carries both
//!    bits, and a debugger passes those of the running program.
//! 2. **Words without a meaning print as `.word 0x....`.** These are the words
//!    the decode table does not list and, with PR set, the double precision
//!    forms that name an odd register (U-5202).
//! 3. **Displacements print as byte offsets**, already scaled by the operand
//!    size. Branches print their target. [`target`] gives the address that a
//!    PC-relative form names.
//! 4. Immediates print in decimal when the instruction extends their sign
//!    (MOV, ADD, CMP/EQ) and in hexadecimal otherwise.
//!
//! # References
//!
//! Crate root: \[1] individual instruction descriptions, \[4] the syntax of
//! every form, which `tests/decode.rs` checks for all words.

use crate::decode::{self, Op};
use core::fmt;

/// The two FPSCR bits that select the meaning of an FPU encoding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FpuMode {
    /// FPSCR.PR: arithmetic works on double precision registers.
    pub double: bool,
    /// FPSCR.SZ: FMOV moves register pairs.
    pub pair: bool,
}

/// One instruction at an address, printed by its `Display` form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Disassembly {
    /// Address of the instruction; branch targets depend on it.
    pub address: u32,
    pub word: u16,
    pub mode: FpuMode,
}

/// The address a PC-relative form names: the target of a branch, or the data
/// address of MOV.W, MOV.L and MOVA. `None` for every other instruction.
#[must_use]
pub fn target(address: u32, word: u16) -> Option<u32> {
    Some(match decode::decode(word) {
        Op::Bf | Op::Bfs | Op::Bt | Op::Bts => decode::branch8_target(address, word),
        Op::Bra | Op::Bsr => decode::branch12_target(address, word),
        Op::MovPcW => decode::pc_relative_word(address, word),
        Op::MovPcL | Op::Mova => decode::pc_relative_long(address, word),
        _ => return None,
    })
}

impl fmt::Display for Disassembly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op = decode::decode(self.word);
        if self.names_odd_double(op) {
            return write!(f, ".word 0x{:04x}", self.word);
        }
        let mut rest = template(op, self.mode);
        while let Some((text, tail)) = rest.split_once('%') {
            f.write_str(text)?;
            let mut symbols = tail.chars();
            self.operand(symbols.next(), f)?;
            rest = symbols.as_str();
        }
        f.write_str(rest)
    }
}

impl Disassembly {
    /// Whether this is a double precision form with an odd register field.
    fn names_odd_double(self, op: Op) -> bool {
        self.mode.double
            && match op {
                Op::Fadd | Op::Fsub | Op::Fmul | Op::Fdiv | Op::FcmpEq | Op::FcmpGt => {
                    self.word & 0x0110 != 0
                }
                Op::Fabs | Op::Fneg | Op::Fsqrt | Op::Float | Op::Ftrc => self.word & 0x0100 != 0,
                _ => false,
            }
    }

    /// Prints the operand a [`template`] symbol stands for.
    fn operand(self, symbol: Option<char>, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = self.word;
        let (n, m) = (decode::n(word), decode::m(word));
        let bytes = decode::imm8(word);
        match symbol {
            Some('n') => write!(f, "r{n}"),
            Some('m') => write!(f, "r{m}"),
            Some('b') => write!(f, "r{}_bank", decode::bank(word)),
            Some('i') => write!(f, "#{}", decode::simm8(word)),
            Some('u') => write!(f, "#0x{bytes:x}"),
            // Displacements of bytes, words and longwords: four bits, then eight.
            Some('1') => write!(f, "0x{:x}", decode::disp4(word)),
            Some('2') => write!(f, "0x{:x}", decode::disp4(word) << 1),
            Some('4') => write!(f, "0x{:x}", decode::disp4(word) << 2),
            Some('B') => write!(f, "0x{bytes:x}"),
            Some('W') => write!(f, "0x{:x}", bytes << 1),
            Some('L') => write!(f, "0x{:x}", bytes << 2),
            Some('t') => write!(f, "0x{:08x}", target(self.address, word).unwrap_or(0)),
            Some('F') => write!(f, "fr{n}"),
            Some('G') => write!(f, "fr{m}"),
            // Arithmetic registers follow PR, transfer registers follow SZ.
            Some('A') => register(f, self.mode.double, n),
            Some('C') => register(f, self.mode.double, m),
            Some('N') => register(f, self.mode.pair, n),
            Some('M') => register(f, self.mode.pair, m),
            Some('D') => write!(f, "dr{}", n & !1),
            Some('V') => write!(f, "fv{}", decode::fv_n(word) << 2),
            Some('U') => write!(f, "fv{}", decode::fv_m(word) << 2),
            Some('w') => write!(f, "0x{word:04x}"),
            _ => Err(fmt::Error),
        }
    }
}

/// A register field as FRn, or as the pair DRn or XDn that it names.
fn register(f: &mut fmt::Formatter<'_>, wide: bool, field: usize) -> fmt::Result {
    match (wide, field & 1) {
        (false, _) => write!(f, "fr{field}"),
        (true, 0) => write!(f, "dr{field}"),
        (true, _) => write!(f, "xd{}", field - 1),
    }
}

/// The text of a form. `%` and a symbol stand for an operand, listed in
/// [`Disassembly::operand`].
#[allow(clippy::too_many_lines)] // One line per instruction form.
fn template(op: Op, mode: FpuMode) -> &'static str {
    let size = |single, pair| if mode.pair { pair } else { single };
    match op {
        Op::Illegal => ".word %w",
        // Data transfer.
        Op::MovImm => "mov %i,%n",
        Op::MovPcW => "mov.w @(%W,pc),%n",
        Op::MovPcL => "mov.l @(%L,pc),%n",
        Op::Mov => "mov %m,%n",
        Op::StoreB => "mov.b %m,@%n",
        Op::StoreW => "mov.w %m,@%n",
        Op::StoreL => "mov.l %m,@%n",
        Op::LoadB => "mov.b @%m,%n",
        Op::LoadW => "mov.w @%m,%n",
        Op::LoadL => "mov.l @%m,%n",
        Op::PushB => "mov.b %m,@-%n",
        Op::PushW => "mov.w %m,@-%n",
        Op::PushL => "mov.l %m,@-%n",
        Op::PopB => "mov.b @%m+,%n",
        Op::PopW => "mov.w @%m+,%n",
        Op::PopL => "mov.l @%m+,%n",
        Op::StoreDispB => "mov.b r0,@(%1,%m)",
        Op::StoreDispW => "mov.w r0,@(%2,%m)",
        Op::StoreDispL => "mov.l %m,@(%4,%n)",
        Op::LoadDispB => "mov.b @(%1,%m),r0",
        Op::LoadDispW => "mov.w @(%2,%m),r0",
        Op::LoadDispL => "mov.l @(%4,%m),%n",
        Op::StoreIndexB => "mov.b %m,@(r0,%n)",
        Op::StoreIndexW => "mov.w %m,@(r0,%n)",
        Op::StoreIndexL => "mov.l %m,@(r0,%n)",
        Op::LoadIndexB => "mov.b @(r0,%m),%n",
        Op::LoadIndexW => "mov.w @(r0,%m),%n",
        Op::LoadIndexL => "mov.l @(r0,%m),%n",
        Op::StoreGbrB => "mov.b r0,@(%B,gbr)",
        Op::StoreGbrW => "mov.w r0,@(%W,gbr)",
        Op::StoreGbrL => "mov.l r0,@(%L,gbr)",
        Op::LoadGbrB => "mov.b @(%B,gbr),r0",
        Op::LoadGbrW => "mov.w @(%W,gbr),r0",
        Op::LoadGbrL => "mov.l @(%L,gbr),r0",
        Op::Mova => "mova @(%L,pc),r0",
        Op::Movt => "movt %n",
        Op::SwapB => "swap.b %m,%n",
        Op::SwapW => "swap.w %m,%n",
        Op::Xtrct => "xtrct %m,%n",
        Op::MovcaL => "movca.l r0,@%n",
        Op::Pref => "pref @%n",
        Op::Ocbi => "ocbi @%n",
        Op::Ocbp => "ocbp @%n",
        Op::Ocbwb => "ocbwb @%n",
        // Arithmetic.
        Op::Add => "add %m,%n",
        Op::AddImm => "add %i,%n",
        Op::Addc => "addc %m,%n",
        Op::Addv => "addv %m,%n",
        Op::CmpEqImm => "cmp/eq %i,r0",
        Op::CmpEq => "cmp/eq %m,%n",
        Op::CmpHs => "cmp/hs %m,%n",
        Op::CmpGe => "cmp/ge %m,%n",
        Op::CmpHi => "cmp/hi %m,%n",
        Op::CmpGt => "cmp/gt %m,%n",
        Op::CmpPz => "cmp/pz %n",
        Op::CmpPl => "cmp/pl %n",
        Op::CmpStr => "cmp/str %m,%n",
        Op::Div1 => "div1 %m,%n",
        Op::Div0s => "div0s %m,%n",
        Op::Div0u => "div0u",
        Op::DmulsL => "dmuls.l %m,%n",
        Op::DmuluL => "dmulu.l %m,%n",
        Op::Dt => "dt %n",
        Op::ExtsB => "exts.b %m,%n",
        Op::ExtsW => "exts.w %m,%n",
        Op::ExtuB => "extu.b %m,%n",
        Op::ExtuW => "extu.w %m,%n",
        Op::MacL => "mac.l @%m+,@%n+",
        Op::MacW => "mac.w @%m+,@%n+",
        Op::MulL => "mul.l %m,%n",
        Op::MulsW => "muls.w %m,%n",
        Op::MuluW => "mulu.w %m,%n",
        Op::Neg => "neg %m,%n",
        Op::Negc => "negc %m,%n",
        Op::Sub => "sub %m,%n",
        Op::Subc => "subc %m,%n",
        Op::Subv => "subv %m,%n",
        // Logic.
        Op::And => "and %m,%n",
        Op::AndImm => "and %u,r0",
        Op::AndByte => "and.b %u,@(r0,gbr)",
        Op::Not => "not %m,%n",
        Op::Or => "or %m,%n",
        Op::OrImm => "or %u,r0",
        Op::OrByte => "or.b %u,@(r0,gbr)",
        Op::TasB => "tas.b @%n",
        Op::Tst => "tst %m,%n",
        Op::TstImm => "tst %u,r0",
        Op::TstByte => "tst.b %u,@(r0,gbr)",
        Op::Xor => "xor %m,%n",
        Op::XorImm => "xor %u,r0",
        Op::XorByte => "xor.b %u,@(r0,gbr)",
        // Shifts.
        Op::Rotl => "rotl %n",
        Op::Rotr => "rotr %n",
        Op::Rotcl => "rotcl %n",
        Op::Rotcr => "rotcr %n",
        Op::Shad => "shad %m,%n",
        Op::Shld => "shld %m,%n",
        Op::Shal => "shal %n",
        Op::Shar => "shar %n",
        Op::Shll => "shll %n",
        Op::Shlr => "shlr %n",
        Op::Shll2 => "shll2 %n",
        Op::Shlr2 => "shlr2 %n",
        Op::Shll8 => "shll8 %n",
        Op::Shlr8 => "shlr8 %n",
        Op::Shll16 => "shll16 %n",
        Op::Shlr16 => "shlr16 %n",
        // Branches.
        Op::Bf => "bf %t",
        Op::Bfs => "bf/s %t",
        Op::Bt => "bt %t",
        Op::Bts => "bt/s %t",
        Op::Bra => "bra %t",
        Op::Braf => "braf %n",
        Op::Bsr => "bsr %t",
        Op::Bsrf => "bsrf %n",
        Op::Jmp => "jmp @%n",
        Op::Jsr => "jsr @%n",
        Op::Rts => "rts",
        // System control.
        Op::Clrmac => "clrmac",
        Op::Clrs => "clrs",
        Op::Clrt => "clrt",
        Op::LdcSr => "ldc %n,sr",
        Op::LdcGbr => "ldc %n,gbr",
        Op::LdcVbr => "ldc %n,vbr",
        Op::LdcSsr => "ldc %n,ssr",
        Op::LdcSpc => "ldc %n,spc",
        Op::LdcDbr => "ldc %n,dbr",
        Op::LdcBank => "ldc %n,%b",
        Op::LdcLSr => "ldc.l @%n+,sr",
        Op::LdcLGbr => "ldc.l @%n+,gbr",
        Op::LdcLVbr => "ldc.l @%n+,vbr",
        Op::LdcLSsr => "ldc.l @%n+,ssr",
        Op::LdcLSpc => "ldc.l @%n+,spc",
        Op::LdcLDbr => "ldc.l @%n+,dbr",
        Op::LdcLBank => "ldc.l @%n+,%b",
        Op::LdsMach => "lds %n,mach",
        Op::LdsMacl => "lds %n,macl",
        Op::LdsPr => "lds %n,pr",
        Op::LdsLMach => "lds.l @%n+,mach",
        Op::LdsLMacl => "lds.l @%n+,macl",
        Op::LdsLPr => "lds.l @%n+,pr",
        Op::Ldtlb => "ldtlb",
        Op::Nop => "nop",
        Op::Rte => "rte",
        Op::Sets => "sets",
        Op::Sett => "sett",
        Op::Sleep => "sleep",
        Op::StcSr => "stc sr,%n",
        Op::StcGbr => "stc gbr,%n",
        Op::StcVbr => "stc vbr,%n",
        Op::StcSsr => "stc ssr,%n",
        Op::StcSpc => "stc spc,%n",
        Op::StcSgr => "stc sgr,%n",
        Op::StcDbr => "stc dbr,%n",
        Op::StcBank => "stc %b,%n",
        Op::StcLSr => "stc.l sr,@-%n",
        Op::StcLGbr => "stc.l gbr,@-%n",
        Op::StcLVbr => "stc.l vbr,@-%n",
        Op::StcLSsr => "stc.l ssr,@-%n",
        Op::StcLSpc => "stc.l spc,@-%n",
        Op::StcLSgr => "stc.l sgr,@-%n",
        Op::StcLDbr => "stc.l dbr,@-%n",
        Op::StcLBank => "stc.l %b,@-%n",
        Op::StsMach => "sts mach,%n",
        Op::StsMacl => "sts macl,%n",
        Op::StsPr => "sts pr,%n",
        Op::StsLMach => "sts.l mach,@-%n",
        Op::StsLMacl => "sts.l macl,@-%n",
        Op::StsLPr => "sts.l pr,@-%n",
        Op::Trapa => "trapa %u",
        // FPU.
        Op::Fldi0 => "fldi0 %F",
        Op::Fldi1 => "fldi1 %F",
        Op::Fmov => "fmov %M,%N",
        Op::FmovLoad => size("fmov.s @%m,%N", "fmov.d @%m,%N"),
        Op::FmovLoadIndex => size("fmov.s @(r0,%m),%N", "fmov.d @(r0,%m),%N"),
        Op::FmovPop => size("fmov.s @%m+,%N", "fmov.d @%m+,%N"),
        Op::FmovStore => size("fmov.s %M,@%n", "fmov.d %M,@%n"),
        Op::FmovPush => size("fmov.s %M,@-%n", "fmov.d %M,@-%n"),
        Op::FmovStoreIndex => size("fmov.s %M,@(r0,%n)", "fmov.d %M,@(r0,%n)"),
        Op::Flds => "flds %F,fpul",
        Op::Fsts => "fsts fpul,%F",
        Op::Fabs => "fabs %A",
        Op::Fneg => "fneg %A",
        Op::Fsqrt => "fsqrt %A",
        Op::Fadd => "fadd %C,%A",
        Op::Fsub => "fsub %C,%A",
        Op::Fmul => "fmul %C,%A",
        Op::Fdiv => "fdiv %C,%A",
        Op::FcmpEq => "fcmp/eq %C,%A",
        Op::FcmpGt => "fcmp/gt %C,%A",
        Op::Fmac => "fmac fr0,%G,%F",
        Op::Float => "float fpul,%A",
        Op::Ftrc => "ftrc %A,fpul",
        Op::Fcnvsd => "fcnvsd fpul,%D",
        Op::Fcnvds => "fcnvds %D,fpul",
        Op::Fipr => "fipr %U,%V",
        Op::Ftrv => "ftrv xmtrx,%V",
        Op::Fsca => "fsca fpul,%D",
        Op::Fsrra => "fsrra %F",
        Op::Fschg => "fschg",
        Op::Frchg => "frchg",
        Op::LdsFpscr => "lds %n,fpscr",
        Op::LdsFpul => "lds %n,fpul",
        Op::LdsLFpscr => "lds.l @%n+,fpscr",
        Op::LdsLFpul => "lds.l @%n+,fpul",
        Op::StsFpscr => "sts fpscr,%n",
        Op::StsFpul => "sts fpul,%n",
        Op::StsLFpscr => "sts.l fpscr,@-%n",
        Op::StsLFpul => "sts.l fpul,@-%n",
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Disassembler for the instructions `decode` knows (plan ticket C-25).
//!
//! The base forms follow \[2] ch. 8 and are pinned by independently
//! assembled words in `tests/encodings.txt`. The simplified forms follow
//! \[2] appendix F. See `simplified` for their selection rules.
//!
use core::fmt::{self, Write};

use crate::decode::{Insn, Op, decode};

mod simplified;

impl Op {
    /// Base mnemonic, without the record, overflow, link or absolute
    /// suffixes.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one arm per mnemonic")]
    pub const fn mnemonic(self) -> &'static str {
        match self {
            Self::Illegal => ".long",
            Self::Twi => "twi",
            Self::Mulli => "mulli",
            Self::Subfic => "subfic",
            Self::Cmpli => "cmpli",
            Self::Cmpi => "cmpi",
            Self::Addic => "addic",
            Self::AddicRc => "addic.",
            Self::Addi => "addi",
            Self::Addis => "addis",
            Self::Bc => "bc",
            Self::Sc => "sc",
            Self::B => "b",
            Self::Rlwimi => "rlwimi",
            Self::Rlwinm => "rlwinm",
            Self::Rlwnm => "rlwnm",
            Self::Ori => "ori",
            Self::Oris => "oris",
            Self::Xori => "xori",
            Self::Xoris => "xoris",
            Self::AndiRc => "andi.",
            Self::AndisRc => "andis.",
            Self::Lwz => "lwz",
            Self::Lwzu => "lwzu",
            Self::Lbz => "lbz",
            Self::Lbzu => "lbzu",
            Self::Stw => "stw",
            Self::Stwu => "stwu",
            Self::Stb => "stb",
            Self::Stbu => "stbu",
            Self::Lhz => "lhz",
            Self::Lhzu => "lhzu",
            Self::Lha => "lha",
            Self::Lhau => "lhau",
            Self::Sth => "sth",
            Self::Sthu => "sthu",
            Self::Lmw => "lmw",
            Self::Stmw => "stmw",
            Self::Lfs => "lfs",
            Self::Lfsu => "lfsu",
            Self::Lfd => "lfd",
            Self::Lfdu => "lfdu",
            Self::Stfs => "stfs",
            Self::Stfsu => "stfsu",
            Self::Stfd => "stfd",
            Self::Stfdu => "stfdu",
            Self::Mcrf => "mcrf",
            Self::Bclr => "bclr",
            Self::Crnor => "crnor",
            Self::Rfi => "rfi",
            Self::Crandc => "crandc",
            Self::Isync => "isync",
            Self::Crxor => "crxor",
            Self::Crnand => "crnand",
            Self::Crand => "crand",
            Self::Creqv => "creqv",
            Self::Crorc => "crorc",
            Self::Cror => "cror",
            Self::Bcctr => "bcctr",
            Self::Cmp => "cmp",
            Self::Tw => "tw",
            Self::Subfc => "subfc",
            Self::Addc => "addc",
            Self::Mulhwu => "mulhwu",
            Self::Mfcr => "mfcr",
            Self::Lwarx => "lwarx",
            Self::Lwzx => "lwzx",
            Self::Slw => "slw",
            Self::Cntlzw => "cntlzw",
            Self::And => "and",
            Self::Cmpl => "cmpl",
            Self::Subf => "subf",
            Self::Dcbst => "dcbst",
            Self::Lwzux => "lwzux",
            Self::Andc => "andc",
            Self::Mulhw => "mulhw",
            Self::Mfmsr => "mfmsr",
            Self::Dcbf => "dcbf",
            Self::Lbzx => "lbzx",
            Self::Neg => "neg",
            Self::Lbzux => "lbzux",
            Self::Nor => "nor",
            Self::Subfe => "subfe",
            Self::Adde => "adde",
            Self::Mtcrf => "mtcrf",
            Self::Mtmsr => "mtmsr",
            Self::Stwcx => "stwcx.",
            Self::Stwx => "stwx",
            Self::Stwux => "stwux",
            Self::Subfze => "subfze",
            Self::Addze => "addze",
            Self::Mtsr => "mtsr",
            Self::Stbx => "stbx",
            Self::Subfme => "subfme",
            Self::Addme => "addme",
            Self::Mullw => "mullw",
            Self::Mtsrin => "mtsrin",
            Self::Dcbtst => "dcbtst",
            Self::Stbux => "stbux",
            Self::Add => "add",
            Self::Dcbt => "dcbt",
            Self::Lhzx => "lhzx",
            Self::Eqv => "eqv",
            Self::Tlbie => "tlbie",
            Self::Eciwx => "eciwx",
            Self::Lhzux => "lhzux",
            Self::Xor => "xor",
            Self::Mfspr => "mfspr",
            Self::Lhax => "lhax",
            Self::Tlbia => "tlbia",
            Self::Mftb => "mftb",
            Self::Lhaux => "lhaux",
            Self::Sthx => "sthx",
            Self::Orc => "orc",
            Self::Ecowx => "ecowx",
            Self::Sthux => "sthux",
            Self::Or => "or",
            Self::Divwu => "divwu",
            Self::Mtspr => "mtspr",
            Self::Dcbi => "dcbi",
            Self::Nand => "nand",
            Self::Divw => "divw",
            Self::Mcrxr => "mcrxr",
            Self::Lswx => "lswx",
            Self::Lwbrx => "lwbrx",
            Self::Lfsx => "lfsx",
            Self::Srw => "srw",
            Self::Tlbsync => "tlbsync",
            Self::Lfsux => "lfsux",
            Self::Mfsr => "mfsr",
            Self::Lswi => "lswi",
            Self::Sync => "sync",
            Self::Lfdx => "lfdx",
            Self::Lfdux => "lfdux",
            Self::Mfsrin => "mfsrin",
            Self::Stswx => "stswx",
            Self::Stwbrx => "stwbrx",
            Self::Stfsx => "stfsx",
            Self::Stfsux => "stfsux",
            Self::Stswi => "stswi",
            Self::Stfdx => "stfdx",
            Self::Stfdux => "stfdux",
            Self::Lhbrx => "lhbrx",
            Self::Sraw => "sraw",
            Self::Srawi => "srawi",
            Self::Eieio => "eieio",
            Self::Sthbrx => "sthbrx",
            Self::Extsh => "extsh",
            Self::Extsb => "extsb",
            Self::Tlbld => "tlbld",
            Self::Icbi => "icbi",
            Self::Stfiwx => "stfiwx",
            Self::Tlbli => "tlbli",
            Self::Dcbz => "dcbz",
            Self::Fdivs => "fdivs",
            Self::Fsubs => "fsubs",
            Self::Fadds => "fadds",
            Self::Fres => "fres",
            Self::Fmuls => "fmuls",
            Self::Fmsubs => "fmsubs",
            Self::Fmadds => "fmadds",
            Self::Fnmsubs => "fnmsubs",
            Self::Fnmadds => "fnmadds",
            Self::Fdiv => "fdiv",
            Self::Fsub => "fsub",
            Self::Fadd => "fadd",
            Self::Fsel => "fsel",
            Self::Fmul => "fmul",
            Self::Frsqrte => "frsqrte",
            Self::Fmsub => "fmsub",
            Self::Fmadd => "fmadd",
            Self::Fnmsub => "fnmsub",
            Self::Fnmadd => "fnmadd",
            Self::Fcmpu => "fcmpu",
            Self::Frsp => "frsp",
            Self::Fctiw => "fctiw",
            Self::Fctiwz => "fctiwz",
            Self::Fcmpo => "fcmpo",
            Self::Mtfsb1 => "mtfsb1",
            Self::Fneg => "fneg",
            Self::Mcrfs => "mcrfs",
            Self::Mtfsb0 => "mtfsb0",
            Self::Fmr => "fmr",
            Self::Mtfsfi => "mtfsfi",
            Self::Fnabs => "fnabs",
            Self::Fabs => "fabs",
            Self::Mffs => "mffs",
            Self::Mtfsf => "mtfsf",
        }
    }
}

/// Operand layouts the disassembler writes out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// No operands.
    Bare,
    /// `rD,rA,SIMM`.
    DArith,
    /// `rA,rS,UIMM`.
    DLogic,
    /// `crfD,rA,SIMM`.
    DCompareSigned,
    /// `crfD,rA,UIMM`.
    DCompareUnsigned,
    /// `rD,d(rA)` or `frD,d(rA)`.
    DMemory,
    /// `rD,rA,rB` with the overflow and record suffixes.
    XArith,
    /// `rD,rA` with the overflow and record suffixes.
    XArithUnary,
    /// `rA,rS,rB` with the record suffix.
    XLogic,
    /// `rA,rS` with the record suffix.
    XLogicUnary,
    /// `rA,rS,SH` with the record suffix.
    ShiftImmediate,
    /// `rA,rS,SH,MB,ME` with the record suffix.
    RotateImmediate,
    /// `rA,rS,rB,MB,ME` with the record suffix.
    RotateRegister,
    /// `crfD,rA,rB`.
    XCompare,
    /// `rD,rA,rB` or `frD,rA,rB`.
    XMemory,
    /// `rA,rB`.
    Cache,
    /// Target address, with the link and absolute suffixes.
    Branch,
    /// `BO,BI,target`, with the link and absolute suffixes.
    BranchConditional,
    /// `BO,BI`, with the link suffix.
    BranchRegister,
    /// `crbD,crbA,crbB`.
    ConditionLogic,
    /// `rD,SPR`.
    MoveFromSpr,
    /// `SPR,rS`.
    MoveToSpr,
    /// `rD` or `rS` alone.
    Register,
    /// `rB` alone.
    RegisterB,
    /// `rD,rA,NB`.
    StringImmediate,
    /// `TO,rA,rB`.
    Trap,
    /// `TO,rA,SIMM`.
    TrapImmediate,
    /// `crfD,crfS`.
    ConditionField,
    /// `crfD`.
    ConditionFieldAlone,
    /// `CRM,rS`.
    MoveToCr,
    /// `rD,SR`.
    MoveFromSegment,
    /// `SR,rS`.
    MoveToSegment,
    /// `rD,rB` or `rS,rB`.
    SegmentIndirect,
    /// `frD,frA,frB` with the record suffix.
    FloatAb,
    /// `frD,frA,frC` with the record suffix.
    FloatAc,
    /// `frD,frA,frC,frB` with the record suffix.
    FloatAcb,
    /// `frD,frB` with the record suffix.
    FloatB,
    /// `crfD,frA,frB`.
    FloatCompare,
    /// `frD` with the record suffix.
    FloatStatus,
    /// `FM,frB` with the record suffix.
    MoveToStatus,
    /// `crfD,IMM` with the record suffix.
    MoveToStatusImmediate,
    /// `crbD` with the record suffix.
    StatusBit,
    /// Not an instruction: the word as data.
    Word,
}

#[allow(clippy::too_many_lines, reason = "one row per mnemonic")]
const fn form(op: Op) -> Form {
    use Op as O;
    match op {
        O::Sc | O::Rfi | O::Sync | O::Isync | O::Eieio | O::Tlbia | O::Tlbsync => Form::Bare,
        O::Addi | O::Addis | O::Addic | O::AddicRc | O::Subfic | O::Mulli => Form::DArith,
        O::Ori | O::Oris | O::Xori | O::Xoris | O::AndiRc | O::AndisRc => Form::DLogic,
        O::Cmpi => Form::DCompareSigned,
        O::Cmpli => Form::DCompareUnsigned,
        O::Lwz
        | O::Lwzu
        | O::Lbz
        | O::Lbzu
        | O::Stw
        | O::Stwu
        | O::Stb
        | O::Stbu
        | O::Lhz
        | O::Lhzu
        | O::Lha
        | O::Lhau
        | O::Sth
        | O::Sthu
        | O::Lmw
        | O::Stmw
        | O::Lfs
        | O::Lfsu
        | O::Lfd
        | O::Lfdu
        | O::Stfs
        | O::Stfsu
        | O::Stfd
        | O::Stfdu => Form::DMemory,
        O::Add
        | O::Addc
        | O::Adde
        | O::Subf
        | O::Subfc
        | O::Subfe
        | O::Mullw
        | O::Mulhw
        | O::Mulhwu
        | O::Divw
        | O::Divwu => Form::XArith,
        O::Addze | O::Addme | O::Subfze | O::Subfme | O::Neg => Form::XArithUnary,
        O::And
        | O::Andc
        | O::Or
        | O::Orc
        | O::Xor
        | O::Nor
        | O::Nand
        | O::Eqv
        | O::Slw
        | O::Srw
        | O::Sraw => Form::XLogic,
        O::Extsb | O::Extsh | O::Cntlzw => Form::XLogicUnary,
        O::Srawi => Form::ShiftImmediate,
        O::Rlwinm | O::Rlwimi => Form::RotateImmediate,
        O::Rlwnm => Form::RotateRegister,
        O::Cmp | O::Cmpl => Form::XCompare,
        O::Lwzx
        | O::Lwzux
        | O::Lbzx
        | O::Lbzux
        | O::Lhzx
        | O::Lhzux
        | O::Lhax
        | O::Lhaux
        | O::Lwbrx
        | O::Lhbrx
        | O::Lwarx
        | O::Stwx
        | O::Stwux
        | O::Stbx
        | O::Stbux
        | O::Sthx
        | O::Sthux
        | O::Stwbrx
        | O::Sthbrx
        | O::Stwcx
        | O::Lswx
        | O::Stswx
        | O::Eciwx
        | O::Ecowx
        | O::Lfsx
        | O::Lfsux
        | O::Lfdx
        | O::Lfdux
        | O::Stfsx
        | O::Stfsux
        | O::Stfdx
        | O::Stfdux
        | O::Stfiwx => Form::XMemory,
        O::Dcbz | O::Dcbt | O::Dcbtst | O::Dcbst | O::Dcbf | O::Dcbi | O::Icbi => Form::Cache,
        O::B => Form::Branch,
        O::Bc => Form::BranchConditional,
        O::Bclr | O::Bcctr => Form::BranchRegister,
        O::Crand | O::Cror | O::Crxor | O::Crnand | O::Crnor | O::Creqv | O::Crandc | O::Crorc => {
            Form::ConditionLogic
        }
        O::Mfspr | O::Mftb => Form::MoveFromSpr,
        O::Mtspr => Form::MoveToSpr,
        O::Mfcr | O::Mfmsr | O::Mtmsr => Form::Register,
        O::Tlbie | O::Tlbld | O::Tlbli => Form::RegisterB,
        O::Lswi | O::Stswi => Form::StringImmediate,
        O::Tw => Form::Trap,
        O::Twi => Form::TrapImmediate,
        O::Mcrf | O::Mcrfs => Form::ConditionField,
        O::Mcrxr => Form::ConditionFieldAlone,
        O::Mtcrf => Form::MoveToCr,
        O::Mfsr => Form::MoveFromSegment,
        O::Mtsr => Form::MoveToSegment,
        O::Mfsrin | O::Mtsrin => Form::SegmentIndirect,
        O::Fadd | O::Fsub | O::Fdiv | O::Fadds | O::Fsubs | O::Fdivs => Form::FloatAb,
        O::Fmul | O::Fmuls => Form::FloatAc,
        O::Fmadd
        | O::Fmsub
        | O::Fnmadd
        | O::Fnmsub
        | O::Fmadds
        | O::Fmsubs
        | O::Fnmadds
        | O::Fnmsubs
        | O::Fsel => Form::FloatAcb,
        O::Fres
        | O::Frsqrte
        | O::Frsp
        | O::Fctiw
        | O::Fctiwz
        | O::Fmr
        | O::Fneg
        | O::Fabs
        | O::Fnabs => Form::FloatB,
        O::Fcmpu | O::Fcmpo => Form::FloatCompare,
        O::Mffs => Form::FloatStatus,
        O::Mtfsf => Form::MoveToStatus,
        O::Mtfsfi => Form::MoveToStatusImmediate,
        O::Mtfsb0 | O::Mtfsb1 => Form::StatusBit,
        O::Illegal => Form::Word,
    }
}

/// True when bits 6-10 name a floating-point register.
const fn float_operand(op: Op) -> bool {
    use Op as O;
    matches!(
        op,
        O::Lfs
            | O::Lfsu
            | O::Lfd
            | O::Lfdu
            | O::Stfs
            | O::Stfsu
            | O::Stfd
            | O::Stfdu
            | O::Lfsx
            | O::Lfsux
            | O::Lfdx
            | O::Lfdux
            | O::Stfsx
            | O::Stfsux
            | O::Stfdx
            | O::Stfdux
            | O::Stfiwx
    )
}

/// Write the disassembly of `word` at address `pc`, preferring a simplified mnemonic.
///
/// # Errors
/// Whatever `out` returns.
pub fn disassemble<W: Write>(word: u32, pc: u32, out: &mut W) -> fmt::Result {
    let i = Insn(word);
    let op = decode(word);
    simplified::write(out, op, i, pc).unwrap_or_else(|| write_base(out, op, i, pc))
}

/// Write the base mnemonic and operands of `word` at address `pc`.
///
/// # Errors
/// Whatever `out` returns.
pub fn disassemble_base<W: Write>(word: u32, pc: u32, out: &mut W) -> fmt::Result {
    write_base(out, decode(word), Insn(word), pc)
}

const fn branch_target(pc: u32, displacement: u32, absolute: bool) -> u32 {
    if absolute {
        displacement
    } else {
        pc.wrapping_add(displacement)
    }
}

fn write_base<W: Write>(out: &mut W, op: Op, i: Insn, pc: u32) -> fmt::Result {
    let name = op.mnemonic();
    let (d, a, b) = (i.d(), i.a(), i.b());
    let record = if i.rc() { "." } else { "" };
    let overflow = if i.oe() { "o" } else { "" };
    let link = if i.rc() { "l" } else { "" };
    let absolute = if i.aa() { "a" } else { "" };
    let bank = if float_operand(op) { "f" } else { "r" };
    let signed = i.simm() as i32;
    match form(op) {
        Form::Bare => out.write_str(name),
        Form::DArith => write!(out, "{name} r{d},r{a},{signed}"),
        Form::DLogic => write!(out, "{name} r{a},r{d},0x{:x}", i.uimm()),
        Form::DCompareSigned => write!(out, "{name} cr{},r{a},{signed}", i.crfd()),
        Form::DCompareUnsigned => write!(out, "{name} cr{},r{a},0x{:x}", i.crfd(), i.uimm()),
        Form::DMemory => write!(out, "{name} {bank}{d},{signed}(r{a})"),
        Form::XArith => write!(out, "{name}{overflow}{record} r{d},r{a},r{b}"),
        Form::XArithUnary => write!(out, "{name}{overflow}{record} r{d},r{a}"),
        Form::XLogic => write!(out, "{name}{record} r{a},r{d},r{b}"),
        Form::XLogicUnary => write!(out, "{name}{record} r{a},r{d}"),
        Form::ShiftImmediate => write!(out, "{name}{record} r{a},r{d},{b}"),
        Form::RotateImmediate => {
            write!(out, "{name}{record} r{a},r{d},{b},{},{}", i.c(), i.me())
        }
        Form::RotateRegister => {
            write!(out, "{name}{record} r{a},r{d},r{b},{},{}", i.c(), i.me())
        }
        Form::XCompare => write!(out, "{name} cr{},r{a},r{b}", i.crfd()),
        Form::XMemory => write!(out, "{name} {bank}{d},r{a},r{b}"),
        Form::Cache => write!(out, "{name} r{a},r{b}"),
        Form::Branch => {
            let target = branch_target(pc, i.li(), i.aa());
            write!(out, "{name}{link}{absolute} 0x{target:08x}")
        }
        Form::BranchConditional => {
            let target = branch_target(pc, i.bd(), i.aa());
            write!(out, "{name}{link}{absolute} {d},{a},0x{target:08x}")
        }
        Form::BranchRegister => write!(out, "{name}{link} {d},{a}"),
        Form::ConditionLogic => write!(out, "{name} {d},{a},{b}"),
        Form::MoveFromSpr => write!(out, "{name} r{d},{}", i.spr()),
        Form::MoveToSpr => write!(out, "{name} {},r{d}", i.spr()),
        Form::Register => write!(out, "{name} r{d}"),
        Form::RegisterB => write!(out, "{name} r{b}"),
        Form::StringImmediate => write!(out, "{name} r{d},r{a},{b}"),
        Form::Trap => write!(out, "{name} {d},r{a},r{b}"),
        Form::TrapImmediate => write!(out, "{name} {d},r{a},{signed}"),
        Form::ConditionField => write!(out, "{name} cr{},cr{}", i.crfd(), i.crfs()),
        Form::ConditionFieldAlone => write!(out, "{name} cr{}", i.crfd()),
        Form::MoveToCr => write!(out, "{name} 0x{:x},r{d}", i.crm()),
        Form::MoveFromSegment => write!(out, "{name} r{d},{}", i.sr()),
        Form::MoveToSegment => write!(out, "{name} {},r{d}", i.sr()),
        Form::SegmentIndirect => write!(out, "{name} r{d},r{b}"),
        Form::FloatAb => write!(out, "{name}{record} f{d},f{a},f{b}"),
        Form::FloatAc => write!(out, "{name}{record} f{d},f{a},f{}", i.c()),
        Form::FloatAcb => write!(out, "{name}{record} f{d},f{a},f{},f{b}", i.c()),
        Form::FloatB => write!(out, "{name}{record} f{d},f{b}"),
        Form::FloatCompare => write!(out, "{name} cr{},f{a},f{b}", i.crfd()),
        Form::FloatStatus => write!(out, "{name}{record} f{d}"),
        Form::MoveToStatus => write!(out, "{name}{record} 0x{:x},f{b}", i.fm()),
        Form::MoveToStatusImmediate => {
            write!(out, "{name}{record} {},{}", i.crfd(), i.b() >> 1)
        }
        Form::StatusBit => write!(out, "{name}{record} {d}"),
        Form::Word => write!(out, ".long 0x{:08x}", i.0),
    }
}

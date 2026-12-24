// SPDX-License-Identifier: MPL-2.0
//! Canonical simplified mnemonics for 32-bit `PowerPC` (official, \[2]
//! appendix F). These describe the instruction already decoded.
//!
//! 1. `li`/`lis` take priority when the base is zero. For other add
//!    immediates, a representable negation of a negative immediate gives
//!    a subtract mnemonic. A nonnegative `addi` with a register base
//!    prints as `la` (F.2 and F.9).
//! 2. Compare and branch aliases omit the condition field for CR0. For
//!    condition-only branches the mnemonic names the condition, while
//!    branches that also decrement CTR spell out the bit number. For
//!    conditions with several names, prefer the integer comparison name.
//!    A set prediction bit reverses the default, so the suffix is minus for
//!    negative displacements and plus for other targets (F.3 and F.5).
//! 3. Prefer rotates, shifts and clears over extracts when their masks
//!    coincide. A full-width constant rotate names the shorter direction,
//!    and a tie rotates left. A field that wraps stays in base form (F.4).
//! 4. Name SPRs in the appendix that apply to the 603. Both decoded time-base
//!    read opcodes use the same aliases on this processor (F.8, \[1] p. 2-38).
//! 5. Raw operands remain in the base form when no alias matches. For
//!    example, ignored branch fields with noncanonical values keep their
//!    numeric BO and BI operands (F.5).

use core::fmt::{self, Write};

use super::branch_target;
use crate::decode::{Insn, Op};
use crate::reg::spr;

pub(super) fn write<W: Write>(out: &mut W, op: Op, i: Insn, pc: u32) -> Option<fmt::Result> {
    use Op as O;

    let (d, a, b) = (i.d(), i.a(), i.b());
    // The compare field consists of CRfD followed by a reserved bit and L.
    let word_compare = d.trailing_zeros() >= 2;
    let signed = i.simm() as i32;
    let record = if i.rc() { "." } else { "" };
    let result = match op {
        O::Ori if i.0 == 0x6000_0000 => out.write_str("nop"),
        O::Addi if a == 0 => write!(out, "li r{d},{signed}"),
        O::Addis if a == 0 => write!(out, "lis r{d},{signed}"),
        O::Addi if signed >= 0 => write!(out, "la r{d},{signed}(r{a})"),
        O::Addi | O::Addis | O::Addic | O::AddicRc if (-32767..0).contains(&signed) => {
            let name = match op {
                O::Addi => "subi",
                O::Addis => "subis",
                O::Addic => "subic",
                _ => "subic.",
            };
            write!(out, "{name} r{d},r{a},{}", -signed)
        }
        O::Subf | O::Subfc => {
            let name = if op == O::Subf { "sub" } else { "subc" };
            let overflow = if i.oe() { "o" } else { "" };
            write!(out, "{name}{overflow}{record} r{d},r{b},r{a}")
        }
        O::Or if d == b => write!(out, "mr{record} r{a},r{d}"),
        O::Nor if d == b => write!(out, "not{record} r{a},r{d}"),
        O::Mtcrf if i.crm() == 0xFF && i.0 & 0x0010_0801 == 0 => write!(out, "mtcr r{d}"),
        O::Cmpi | O::Cmpli if word_compare => compare(out, op, i),
        O::Cmp | O::Cmpl if word_compare && !i.rc() => compare(out, op, i),
        O::Crxor if d == a && a == b && !i.rc() => write!(out, "crclr {d}"),
        O::Creqv if d == a && a == b && !i.rc() => write!(out, "crset {d}"),
        O::Cror if a == b && !i.rc() => write!(out, "crmove {d},{a}"),
        O::Crnor if a == b && !i.rc() => write!(out, "crnot {d},{a}"),
        O::Twi => return trap(out, i, true),
        O::Tw if !i.rc() => return trap(out, i, false),
        O::Bc | O::Bclr | O::Bcctr => return branch(out, op, i, pc),
        O::Rlwinm | O::Rlwimi | O::Rlwnm => return rotate(out, op, i, record),
        O::Mfspr | O::Mftb | O::Mtspr if !i.rc() => return spr_move(out, op, i),
        _ => return None,
    };
    Some(result)
}

fn compare<W: Write>(out: &mut W, op: Op, i: Insn) -> fmt::Result {
    let name = match op {
        Op::Cmp => "cmpw",
        Op::Cmpl => "cmplw",
        Op::Cmpi => "cmpwi",
        _ => "cmplwi",
    };
    write!(out, "{name} ")?;
    if i.crfd() != 0 {
        write!(out, "cr{},", i.crfd())?;
    }
    write!(out, "r{},", i.a())?;
    match op {
        Op::Cmpi => write!(out, "{}", i.simm() as i32),
        Op::Cmpli => write!(out, "0x{:x}", i.uimm()),
        _ => write!(out, "r{}", i.b()),
    }
}

fn trap<W: Write>(out: &mut W, i: Insn, immediate: bool) -> Option<fmt::Result> {
    let (a, b) = (i.a(), i.b());
    let condition = match i.d() {
        1 => "lgt",
        2 => "llt",
        4 => "eq",
        5 => "lge",
        6 => "lle",
        8 => "gt",
        12 => "ge",
        16 => "lt",
        20 => "le",
        24 => "ne",
        31 if !immediate && a == 0 && b == 0 => return Some(out.write_str("trap")),
        _ => return None,
    };
    Some(if immediate {
        write!(out, "tw{condition}i r{a},{}", i.simm() as i32)
    } else {
        write!(out, "tw{condition} r{a},r{b}")
    })
}

#[derive(Clone, Copy)]
enum BranchOperand {
    None,
    Bit(usize),
    Field(usize),
}

fn branch<W: Write>(out: &mut W, op: Op, i: Insn, pc: u32) -> Option<fmt::Result> {
    let (bo, bi) = (i.d(), i.a());
    let direct = op == Op::Bc;
    // The 603 reserves the field between BI and XO in register branches.
    if !direct && i.b() != 0 {
        return None;
    }
    let field = if bi < 4 {
        BranchOperand::None
    } else {
        BranchOperand::Field(bi / 4)
    };
    let (name, operand) = match bo & !1 {
        4 => (["bge", "ble", "bne", "bns"][bi % 4], field),
        12 => (["blt", "bgt", "beq", "bso"][bi % 4], field),
        0 if op != Op::Bcctr => ("bdnzf", BranchOperand::Bit(bi)),
        2 if op != Op::Bcctr => ("bdzf", BranchOperand::Bit(bi)),
        8 if op != Op::Bcctr => ("bdnzt", BranchOperand::Bit(bi)),
        10 if op != Op::Bcctr => ("bdzt", BranchOperand::Bit(bi)),
        16 if op != Op::Bcctr && bi == 0 => ("bdnz", BranchOperand::None),
        18 if op != Op::Bcctr && bi == 0 => ("bdz", BranchOperand::None),
        20 if !direct && bo == 20 && bi == 0 => ("b", BranchOperand::None),
        _ => return None,
    };
    let register = match op {
        Op::Bclr => "lr",
        Op::Bcctr => "ctr",
        _ => "",
    };
    let link = if i.rc() { "l" } else { "" };
    let absolute = direct && i.aa();
    let address = if absolute { "a" } else { "" };
    let prediction = match (bo & 1, direct && (i.bd() as i32) < 0) {
        (0, _) => "",
        (_, true) => "-",
        _ => "+",
    };
    Some((|| {
        write!(out, "{name}{register}{link}{address}{prediction}")?;
        let separator = match operand {
            BranchOperand::None => " ",
            BranchOperand::Bit(bit) => {
                write!(out, " {bit}")?;
                ","
            }
            BranchOperand::Field(field) => {
                write!(out, " cr{field}")?;
                ","
            }
        };
        if direct {
            let target = branch_target(pc, i.bd(), absolute);
            write!(out, "{separator}0x{target:08x}")?;
        }
        Ok(())
    })())
}

fn rotate<W: Write>(out: &mut W, op: Op, i: Insn, record: &str) -> Option<fmt::Result> {
    let (a, s, shift, begin, end) = (i.a(), i.d(), i.b(), i.c(), i.me() as usize);
    if op == Op::Rlwnm {
        return (begin == 0 && end == 31).then(|| write!(out, "rotlw{record} r{a},r{s},r{shift}"));
    }
    if begin > end {
        return None;
    }
    let width = end - begin + 1;
    let (name, first, second) = if op == Op::Rlwimi {
        if shift == (32 - begin - width) % 32 {
            ("insrwi", width, Some(begin))
        } else if shift == (32 - begin) % 32 {
            ("inslwi", width, Some(begin))
        } else {
            return None;
        }
    } else {
        let start = (shift + 32 - width) % 32;
        match (begin, end) {
            (0, 31) if shift <= 16 => ("rotlwi", shift, None),
            (0, 31) => ("rotrwi", 32 - shift, None),
            (0, _) if shift == 0 => ("clrrwi", 31 - end, None),
            (0, _) if end == 31 - shift => ("slwi", shift, None),
            (_, 31) if shift == 0 => ("clrlwi", begin, None),
            (_, 31) if shift == 32 - begin => ("srwi", begin, None),
            (_, _) if end == 31 - shift => ("clrlslwi", begin + shift, Some(shift)),
            (0, _) if shift + width <= 32 => ("extlwi", width, Some(shift)),
            (_, 31) if start + width <= 32 => ("extrwi", width, Some(start)),
            _ => return None,
        }
    };
    Some(match second {
        Some(second) => write!(out, "{name}{record} r{a},r{s},{first},{second}"),
        None => write!(out, "{name}{record} r{a},r{s},{first}"),
    })
}

fn spr_move<W: Write>(out: &mut W, op: Op, i: Insn) -> Option<fmt::Result> {
    let number = i.spr();
    let reg = i.d();
    let read = op != Op::Mtspr;
    if read {
        match number {
            spr::TBL_READ => return Some(write!(out, "mftb r{reg}")),
            spr::TBU_READ => return Some(write!(out, "mftbu r{reg}")),
            _ if op == Op::Mftb => return None,
            _ => {}
        }
    }

    let (name, index) = match number {
        spr::XER => ("xer", None),
        spr::LR => ("lr", None),
        spr::CTR => ("ctr", None),
        spr::DSISR => ("dsisr", None),
        spr::DAR => ("dar", None),
        spr::DEC => ("dec", None),
        spr::SDR1 => ("sdr1", None),
        spr::SRR0 => ("srr0", None),
        spr::SRR1 => ("srr1", None),
        spr::EAR => ("ear", None),
        spr::PVR if read => ("pvr", None),
        spr::TBL_WRITE if !read => ("tbl", None),
        spr::TBU_WRITE if !read => ("tbu", None),
        spr::SPRG0..=spr::SPRG3 => ("sprg", Some(number - spr::SPRG0)),
        spr::IBAT0U..=543 => {
            let bank = if number < spr::DBAT0U {
                ["ibatu", "ibatl"]
            } else {
                ["dbatu", "dbatl"]
            };
            let offset = number - spr::IBAT0U;
            (bank[(offset & 1) as usize], Some((offset & 7) / 2))
        }
        _ => return None,
    };
    Some(match (read, index) {
        (true, Some(index)) => write!(out, "mf{name} r{reg},{index}"),
        (false, Some(index)) => write!(out, "mt{name} {index},r{reg}"),
        (true, None) => write!(out, "mf{name} r{reg}"),
        (false, None) => write!(out, "mt{name} r{reg}"),
    })
}

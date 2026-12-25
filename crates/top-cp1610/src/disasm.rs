// SPDX-License-Identifier: MPL-2.0
//! Disassembly in the mnemonic style of the SDK-1600 assembler \[3].

use core::fmt::{self, Write};

use crate::{Alu, DECLE_MASK, Mode, Op, ShiftKind, Unary, decode};

const BRANCHES: [&str; 16] = [
    "B", "BC", "BOV", "BPL", "BEQ", "BLT", "BLE", "BUSC", "NOPP", "BNC", "BNOV", "BMI", "BNEQ",
    "BGE", "BGT", "BESC",
];

const fn unary_name(op: Unary) -> &'static str {
    match op {
        Unary::Incr => "INCR",
        Unary::Decr => "DECR",
        Unary::Comr => "COMR",
        Unary::Negr => "NEGR",
        Unary::Adcr => "ADCR",
    }
}

const fn shift_name(kind: ShiftKind) -> &'static str {
    match kind {
        ShiftKind::Swap => "SWAP",
        ShiftKind::Sll => "SLL",
        ShiftKind::Rlc => "RLC",
        ShiftKind::Sllc => "SLLC",
        ShiftKind::Slr => "SLR",
        ShiftKind::Sar => "SAR",
        ShiftKind::Rrc => "RRC",
        ShiftKind::Sarc => "SARC",
    }
}

const fn register_name(op: Alu) -> &'static str {
    match op {
        Alu::Mov => "MOVR",
        Alu::Add => "ADDR",
        Alu::Sub => "SUBR",
        Alu::Cmp => "CMPR",
        Alu::And => "ANDR",
        Alu::Xor => "XORR",
    }
}

const fn memory_name(op: Alu) -> &'static str {
    match op {
        Alu::Mov => "MVI",
        Alu::Add => "ADD",
        Alu::Sub => "SUB",
        Alu::Cmp => "CMP",
        Alu::And => "AND",
        Alu::Xor => "XOR",
    }
}

const fn implied_name(op: Op) -> Option<&'static str> {
    match op {
        Op::Hlt => Some("HLT"),
        Op::Sdbd => Some("SDBD"),
        Op::Eis => Some("EIS"),
        Op::Dis => Some("DIS"),
        Op::Tci => Some("TCI"),
        Op::Clrc => Some("CLRC"),
        Op::Setc => Some("SETC"),
        Op::Nop => Some("NOP"),
        Op::Sin => Some("SIN"),
        _ => None,
    }
}

fn jump<W: Write>(out: &mut W, words: [u16; 3]) -> Result<u8, fmt::Error> {
    let first = words[1] & DECLE_MASK;
    let second = words[2] & DECLE_MASK;
    let target = ((first & 0x00fc) << 8) | second;
    let suffix = match first & 3 {
        1 => "E",
        2 => "D",
        _ => "",
    };
    match (first >> 8) & 3 {
        3 => write!(out, "J{suffix} ${target:04X}")?,
        register => write!(out, "JSR{suffix} R{}, ${target:04X}", register + 4)?,
    }
    Ok(3)
}

fn memory<W: Write>(
    out: &mut W,
    op: Alu,
    mode: Mode,
    reg: u8,
    words: [u16; 3],
    double: bool,
) -> Result<u8, fmt::Error> {
    let name = memory_name(op);
    match mode {
        Mode::Direct => {
            write!(out, "{name} ${:04X}, R{reg}", words[1])?;
            Ok(2)
        }
        Mode::Indirect(7) if double => {
            let value = ((words[2] & 0x00ff) << 8) | (words[1] & 0x00ff);
            write!(out, "{name}I #${value:04X}, R{reg}")?;
            Ok(3)
        }
        Mode::Indirect(7) => {
            write!(out, "{name}I #${:04X}, R{reg}", words[1])?;
            Ok(2)
        }
        Mode::Indirect(6) if matches!(op, Alu::Mov) => {
            write!(out, "PULR R{reg}")?;
            Ok(1)
        }
        Mode::Indirect(pointer) => {
            write!(out, "{name}@ R{pointer}, R{reg}")?;
            Ok(1)
        }
    }
}

/// Writes one instruction as text.
///
/// `address` is where the instruction starts. `words` are the instruction
/// word and the two words after it. `double` says the previous instruction
/// was `SDBD`, which makes an immediate operand two words long. Returns the
/// number of words the instruction occupies.
///
/// # Errors
/// Propagates the writer's error.
pub fn disassemble<W: Write>(
    out: &mut W,
    address: u16,
    words: [u16; 3],
    double: bool,
) -> Result<u8, fmt::Error> {
    let op = decode(words[0]);
    if let Some(name) = implied_name(op) {
        out.write_str(name)?;
        return Ok(1);
    }
    match op {
        Op::Jump => return jump(out, words),
        Op::Memory { op, mode, reg } => return memory(out, op, mode, reg, words, double),
        Op::Single { op, reg } => write!(out, "{} R{reg}", unary_name(op))?,
        Op::Gswd { reg } => write!(out, "GSWD R{reg}")?,
        Op::Rswd { reg } => write!(out, "RSWD R{reg}")?,
        Op::Shift { kind, reg, twice } => {
            let count = if twice { 2 } else { 1 };
            write!(out, "{} R{reg}, {count}", shift_name(kind))?;
        }
        Op::Register { op, src, dst } => write!(out, "{} R{src}, R{dst}", register_name(op))?,
        Op::Branch {
            condition,
            external,
            backward,
        } => {
            let next = address.wrapping_add(2);
            let target = next.wrapping_add(if backward { !words[1] } else { words[1] });
            if external {
                write!(out, "BEXT ${target:04X}, {condition}")?;
            } else {
                let name = BRANCHES[usize::from(condition & 15)];
                write!(out, "{name} ${target:04X}")?;
            }
        }
        Op::Mvo { mode, reg } => match mode {
            Mode::Direct => write!(out, "MVO R{reg}, ${:04X}", words[1])?,
            Mode::Indirect(6) => write!(out, "PSHR R{reg}")?,
            Mode::Indirect(7) => write!(out, "MVOI R{reg}, #${:04X}", words[1])?,
            Mode::Indirect(pointer) => write!(out, "MVO@ R{reg}, R{pointer}")?,
        },
        // Handled by `implied_name` above.
        Op::Hlt
        | Op::Sdbd
        | Op::Eis
        | Op::Dis
        | Op::Tci
        | Op::Clrc
        | Op::Setc
        | Op::Nop
        | Op::Sin => {}
    }
    Ok(op.length())
}

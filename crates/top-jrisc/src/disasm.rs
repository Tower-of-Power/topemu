// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free formatting of the shared decode table.

use core::fmt;

use crate::{
    Decoded, Op, Variant,
    decode::{A, ALT_A, B, MATRIX, R14, R15, decode, quick, signed},
};

pub struct Disassembly {
    pub instruction: Decoded,
    pub target: Option<u32>,
    immediate: Option<u32>,
    bank: u8,
    scoreboard: [u32; 2],
}

/// Decode words in fetch order. A truncated MOVEI returns None.
#[must_use]
pub fn disassemble(
    variant: Variant,
    pc: u32,
    words: &[u16],
    bank: u8,
    scoreboard: [u32; 2],
) -> Option<Disassembly> {
    let instruction = decode(variant, *words.first()?);
    let immediate = if instruction.op == Op::Movei {
        Some(u32::from(*words.get(1)?) | u32::from(*words.get(2)?) << 16)
    } else {
        None
    };
    let target = (instruction.op == Op::Jr).then(|| {
        pc.wrapping_add(2)
            .wrapping_add_signed(2 * signed(instruction.a))
            & 0xff_ffff
    });
    Some(Disassembly {
        instruction,
        target,
        immediate,
        bank: bank & 1,
        scoreboard,
    })
}

impl fmt::Display for Disassembly {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Decoded { op, a, b, .. } = self.instruction;
        let bank = self.bank;
        let alt = bank ^ 1;
        let (mnemonic, index) = match op {
            Op::Load14 | Op::Load14q => ("LOAD", 14),
            Op::Load15 | Op::Load15q => ("LOAD", 15),
            Op::Store14 | Op::Store14q => ("STORE", 14),
            Op::Store15 | Op::Store15q => ("STORE", 15),
            Op::Pack if a != 0 => ("UNPACK", 0),
            Op::Movepc => ("MOVE", 0),
            _ => ("", 0),
        };
        if mnemonic.is_empty() {
            out.write_str(format_op(op))?;
        } else {
            out.write_str(mnemonic)?;
        }
        match op {
            Op::Nop => Ok(()),
            Op::Reserved => write!(
                out,
                " ${:04X}",
                (62_u16 << 10) | (u16::from(a) << 5) | u16::from(b)
            ),
            Op::Neg
            | Op::Not
            | Op::Resmac
            | Op::Abs
            | Op::Sat8
            | Op::Sat16
            | Op::Sat16s
            | Op::Sat24
            | Op::Sat32s
            | Op::Mirror
            | Op::Pack => {
                write!(out, " B{bank}:R{b}")
            }
            Op::Movepc => write!(out, " PC,B{bank}:R{b}"),
            Op::Moveta => write!(out, " B{bank}:R{a},B{alt}:R{b}"),
            Op::Movefa => write!(out, " B{alt}:R{a},B{bank}:R{b}"),
            Op::Movei => write!(
                out,
                " #${:08X},B{bank}:R{b}",
                self.immediate.unwrap_or_default()
            ),
            Op::Jr => write!(out, " CC${b:02X},${:06X}", self.target.unwrap_or_default()),
            Op::Jump => write!(out, " CC${b:02X},(B{bank}:R{a})"),
            Op::Addq
            | Op::Addqt
            | Op::Subq
            | Op::Subqt
            | Op::Shrq
            | Op::Sharq
            | Op::Rorq
            | Op::Addqmod
            | Op::Subqmod => {
                write!(out, " #{},B{bank}:R{b}", quick(a))
            }
            Op::Shlq => write!(out, " #{},B{bank}:R{b}", 32 - a),
            Op::Cmpq => write!(out, " #{},B{bank}:R{b}", signed(a)),
            Op::Btst | Op::Bset | Op::Bclr | Op::Moveq => write!(out, " #{a},B{bank}:R{b}"),
            Op::Loadb | Op::Loadw | Op::Load | Op::Loadp => {
                write!(out, " (B{bank}:R{a}),B{bank}:R{b}")
            }
            Op::Storeb | Op::Storew | Op::Store | Op::Storep => {
                write!(out, " B{bank}:R{b},(B{bank}:R{a})")
            }
            Op::Load14q | Op::Load15q => {
                write!(out, " (B{bank}:R{index}+{}),B{bank}:R{b}", 4 * quick(a))
            }
            Op::Store14q | Op::Store15q => {
                write!(out, " B{bank}:R{b},(B{bank}:R{index}+{})", 4 * quick(a))
            }
            Op::Load14 | Op::Load15 => write!(out, " (B{bank}:R{index}+R{a}),B{bank}:R{b}"),
            Op::Store14 | Op::Store15 => write!(out, " B{bank}:R{b},(B{bank}:R{index}+R{a})"),
            Op::Mmult => write!(out, " B1:R{a},B{bank}:R{b}"),
            _ => write!(out, " B{bank}:R{a},B{bank}:R{b}"),
        }?;
        self.hazards(out)
    }
}

impl Disassembly {
    fn hazards(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Decoded { op, a, b, form, .. } = self.instruction;
        let bank = self.bank;
        let alt = bank ^ 1;
        for (flag, source_bank, register) in [
            (A, bank, a),
            (B, bank, b),
            (ALT_A, alt, a),
            (R14, bank, 14),
            (R15, bank, 15),
        ] {
            if form.reads & flag != 0
                && self.scoreboard[usize::from(source_bank)] & (1 << register) != 0
            {
                write!(out, " [RAW B{source_bank}:R{register}]")?;
            }
        }
        let written_bank = if op == Op::Moveta { alt } else { bank };
        if matches!(
            op,
            Op::Move
                | Op::Moveq
                | Op::Moveta
                | Op::Movefa
                | Op::Movei
                | Op::Movepc
                | Op::Resmac
                | Op::Loadb
                | Op::Loadw
                | Op::Load
                | Op::Loadp
                | Op::Load14
                | Op::Load15
                | Op::Load14q
                | Op::Load15q
                | Op::Mmult
                | Op::Mtoi
                | Op::Normi
        ) && self.scoreboard[usize::from(written_bank)] & (1 << b) != 0
        {
            write!(out, " [WAW B{written_bank}:R{b}]")?;
        }
        if form.reads_flags {
            out.write_str(" [FLAGS]")?;
        }
        if form.reads & MATRIX != 0 {
            out.write_str(" [MAC/MTX]")?;
        }
        match op {
            Op::Jump | Op::Jr => out.write_str(" [PC+2]"),
            Op::Loadp | Op::Storep => out.write_str(" [MEM/HIDATA]"),
            Op::Load
            | Op::Loadb
            | Op::Loadw
            | Op::Load14
            | Op::Load15
            | Op::Load14q
            | Op::Load15q
            | Op::Store
            | Op::Storeb
            | Op::Storew => out.write_str(" [MEM]"),
            Op::Store14 | Op::Store15 | Op::Store14q | Op::Store15q => out.write_str(" [MEM/RAW]"),
            Op::Div => out.write_str(" [DIV]"),
            Op::Imultn | Op::Imacn | Op::Resmac => out.write_str(" [MAC]"),
            _ => Ok(()),
        }
    }
}

const fn format_op(op: Op) -> &'static str {
    match op {
        Op::Add => "ADD",
        Op::Addc => "ADDC",
        Op::Addq => "ADDQ",
        Op::Addqt => "ADDQT",
        Op::Sub => "SUB",
        Op::Subc => "SUBC",
        Op::Subq => "SUBQ",
        Op::Subqt => "SUBQT",
        Op::Neg => "NEG",
        Op::And => "AND",
        Op::Or => "OR",
        Op::Xor => "XOR",
        Op::Not => "NOT",
        Op::Btst => "BTST",
        Op::Bset => "BSET",
        Op::Bclr => "BCLR",
        Op::Mult => "MULT",
        Op::Imult => "IMULT",
        Op::Imultn => "IMULTN",
        Op::Resmac => "RESMAC",
        Op::Imacn => "IMACN",
        Op::Div => "DIV",
        Op::Abs => "ABS",
        Op::Sh => "SH",
        Op::Shlq => "SHLQ",
        Op::Shrq => "SHRQ",
        Op::Sha => "SHA",
        Op::Sharq => "SHARQ",
        Op::Ror => "ROR",
        Op::Rorq => "RORQ",
        Op::Cmp => "CMP",
        Op::Cmpq => "CMPQ",
        Op::Sat8 => "SAT8",
        Op::Sat16 => "SAT16",
        Op::Sat16s => "SAT16S",
        Op::Subqmod => "SUBQMOD",
        Op::Move | Op::Movepc => "MOVE",
        Op::Moveq => "MOVEQ",
        Op::Moveta => "MOVETA",
        Op::Movefa => "MOVEFA",
        Op::Movei => "MOVEI",
        Op::Loadb => "LOADB",
        Op::Loadw => "LOADW",
        Op::Load | Op::Load14 | Op::Load15 | Op::Load14q | Op::Load15q => "LOAD",
        Op::Loadp => "LOADP",
        Op::Sat32s => "SAT32S",
        Op::Storeb => "STOREB",
        Op::Storew => "STOREW",
        Op::Store | Op::Store14 | Op::Store15 | Op::Store14q | Op::Store15q => "STORE",
        Op::Storep => "STOREP",
        Op::Mirror => "MIRROR",
        Op::Jump => "JUMP",
        Op::Jr => "JR",
        Op::Mmult => "MMULT",
        Op::Mtoi => "MTOI",
        Op::Normi => "NORMI",
        Op::Nop => "NOP",
        Op::Sat24 => "SAT24",
        Op::Reserved => "DC.W",
        Op::Pack => "PACK",
        Op::Addqmod => "ADDQMOD",
    }
}

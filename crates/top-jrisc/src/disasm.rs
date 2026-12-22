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
        use Op::*;
        let Decoded { op, a, b, form, .. } = self.instruction;
        let bank = self.bank;
        let alt = bank ^ 1;
        let (mnemonic, index) = match op {
            Load14 | Load14q => ("LOAD", 14),
            Load15 | Load15q => ("LOAD", 15),
            Store14 | Store14q => ("STORE", 14),
            Store15 | Store15q => ("STORE", 15),
            Pack if a != 0 => ("UNPACK", 0),
            Movepc => ("MOVE", 0),
            _ => ("", 0),
        };
        if mnemonic.is_empty() {
            out.write_str(format_op(op))?;
        } else {
            out.write_str(mnemonic)?;
        }
        match op {
            Nop => {}
            Reserved => write!(
                out,
                " ${:04X}",
                (62_u16 << 10) | (u16::from(a) << 5) | u16::from(b)
            )?,
            Neg | Not | Resmac | Abs | Sat8 | Sat16 | Sat16s | Sat24 | Sat32s | Mirror | Pack => {
                write!(out, " B{bank}:R{b}")?
            }
            Movepc => write!(out, " PC,B{bank}:R{b}")?,
            Moveta => write!(out, " B{bank}:R{a},B{alt}:R{b}")?,
            Movefa => write!(out, " B{alt}:R{a},B{bank}:R{b}")?,
            Movei => write!(
                out,
                " #${:08X},B{bank}:R{b}",
                self.immediate.unwrap_or_default()
            )?,
            Jr => write!(out, " CC${b:02X},${:06X}", self.target.unwrap_or_default())?,
            Jump => write!(out, " CC${b:02X},(B{bank}:R{a})")?,
            Addq | Addqt | Subq | Subqt | Shrq | Sharq | Rorq | Addqmod | Subqmod => {
                write!(out, " #{},B{bank}:R{b}", quick(a))?
            }
            Shlq => write!(out, " #{},B{bank}:R{b}", 32 - a)?,
            Cmpq => write!(out, " #{},B{bank}:R{b}", signed(a))?,
            Btst | Bset | Bclr | Moveq => write!(out, " #{a},B{bank}:R{b}")?,
            Loadb | Loadw | Load | Loadp => write!(out, " (B{bank}:R{a}),B{bank}:R{b}")?,
            Storeb | Storew | Store | Storep => write!(out, " B{bank}:R{b},(B{bank}:R{a})")?,
            Load14q | Load15q => write!(out, " (B{bank}:R{index}+{}),B{bank}:R{b}", 4 * quick(a))?,
            Store14q | Store15q => {
                write!(out, " B{bank}:R{b},(B{bank}:R{index}+{})", 4 * quick(a))?
            }
            Load14 | Load15 => write!(out, " (B{bank}:R{index}+R{a}),B{bank}:R{b}")?,
            Store14 | Store15 => write!(out, " B{bank}:R{b},(B{bank}:R{index}+R{a})")?,
            Mmult => write!(out, " B1:R{a},B{bank}:R{b}")?,
            _ => write!(out, " B{bank}:R{a},B{bank}:R{b}")?,
        }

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
        let written_bank = if op == Moveta { alt } else { bank };
        if matches!(
            op,
            Move | Moveq
                | Moveta
                | Movefa
                | Movei
                | Movepc
                | Resmac
                | Loadb
                | Loadw
                | Load
                | Loadp
                | Load14
                | Load15
                | Load14q
                | Load15q
                | Mmult
                | Mtoi
                | Normi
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
            Jump | Jr => out.write_str(" [PC+2]"),
            Loadp | Storep => out.write_str(" [MEM/HIDATA]"),
            Load | Loadb | Loadw | Load14 | Load15 | Load14q | Load15q | Store | Storeb
            | Storew => out.write_str(" [MEM]"),
            Store14 | Store15 | Store14q | Store15q => out.write_str(" [MEM/RAW]"),
            Div => out.write_str(" [DIV]"),
            Imultn | Imacn | Resmac => out.write_str(" [MAC]"),
            _ => Ok(()),
        }
    }
}

const fn format_op(op: Op) -> &'static str {
    use Op::*;
    match op {
        Add => "ADD",
        Addc => "ADDC",
        Addq => "ADDQ",
        Addqt => "ADDQT",
        Sub => "SUB",
        Subc => "SUBC",
        Subq => "SUBQ",
        Subqt => "SUBQT",
        Neg => "NEG",
        And => "AND",
        Or => "OR",
        Xor => "XOR",
        Not => "NOT",
        Btst => "BTST",
        Bset => "BSET",
        Bclr => "BCLR",
        Mult => "MULT",
        Imult => "IMULT",
        Imultn => "IMULTN",
        Resmac => "RESMAC",
        Imacn => "IMACN",
        Div => "DIV",
        Abs => "ABS",
        Sh => "SH",
        Shlq => "SHLQ",
        Shrq => "SHRQ",
        Sha => "SHA",
        Sharq => "SHARQ",
        Ror => "ROR",
        Rorq => "RORQ",
        Cmp => "CMP",
        Cmpq => "CMPQ",
        Sat8 => "SAT8",
        Sat16 => "SAT16",
        Sat16s => "SAT16S",
        Subqmod => "SUBQMOD",
        Move | Movepc => "MOVE",
        Moveq => "MOVEQ",
        Moveta => "MOVETA",
        Movefa => "MOVEFA",
        Movei => "MOVEI",
        Loadb => "LOADB",
        Loadw => "LOADW",
        Load | Load14 | Load15 | Load14q | Load15q => "LOAD",
        Loadp => "LOADP",
        Sat32s => "SAT32S",
        Storeb => "STOREB",
        Storew => "STOREW",
        Store | Store14 | Store15 | Store14q | Store15q => "STORE",
        Storep => "STOREP",
        Mirror => "MIRROR",
        Jump => "JUMP",
        Jr => "JR",
        Mmult => "MMULT",
        Mtoi => "MTOI",
        Normi => "NORMI",
        Nop => "NOP",
        Sat24 => "SAT24",
        Reserved => "DC.W",
        Pack => "PACK",
        Addqmod => "ADDQMOD",
    }
}

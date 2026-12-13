// SPDX-License-Identifier: MPL-2.0
use super::{Cursor, M68K};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

pub(super) struct M68kForm {
    pub(super) bytes: u8,
    pub(super) name: &'static str,
    pub(super) family: &'static str,
    pub(super) size: &'static str,
    pub(super) ea: &'static str,
    pub(super) dst: &'static str,
}

fn immediate(cursor: &mut Cursor<'_>, size: &str) -> Option<String> {
    let high = cursor.word()?;
    Some(match size {
        "L" => format!("#${high:04X}{:04X}", cursor.word()?),
        "B" => format!("#${:02X}", high & 255),
        _ => format!("#${high:04X}"),
    })
}

// Addressing modes and brief extensions: crates/top-m68000/src/lib.rs §§4.1–4.2.
fn ea(cursor: &mut Cursor<'_>, mode: &str, r: u16, size: &str) -> Option<String> {
    Some(match mode {
        "Dn" => format!("D{r}"),
        "An" => format!("A{r}"),
        "ind" => format!("(A{r})"),
        "post" => format!("(A{r})+"),
        "pre" => format!("-(A{r})"),
        "disp" => format!("({},A{r})", cursor.signed_word()?),
        "pcDisp" => {
            let base = cursor.pc.wrapping_add(u32::try_from(cursor.pos).ok()?);
            let d = cursor.signed_word()?;
            format!("(${:06X},PC)", cursor.relative(base, d.into(), 0xff_ffff))
        }
        "idx" | "pcIdx" => {
            let ext = cursor.word()?;
            let base = if mode == "idx" {
                format!("A{r}")
            } else {
                "PC".into()
            };
            let reg = if ext & 0x8000 == 0 { 'D' } else { 'A' };
            let width = if ext & 0x0800 == 0 { 'W' } else { 'L' };
            let d = i8::from_ne_bytes([ext.to_be_bytes()[1]]);
            let displacement = if mode == "pcIdx" {
                let base_pc = cursor.pc.wrapping_add(u32::try_from(cursor.pos - 2).ok()?);
                format!("${:06X}", cursor.relative(base_pc, d.into(), 0xff_ffff))
            } else {
                d.to_string()
            };
            format!("({displacement},{base},{reg}{}.{width})", (ext >> 12) & 7)
        }
        "absW" => format!("${:04X}.W", cursor.word()?),
        "absL" => format!("${:04X}{:04X}.L", cursor.word()?, cursor.word()?),
        "imm" => immediate(cursor, size)?,
        _ => unreachable!("unknown extract EA {mode}"),
    })
}

const CONDITIONS: [&str; 16] = [
    "T", "F", "HI", "LS", "CC", "CS", "NE", "EQ", "VC", "VS", "PL", "MI", "GE", "LT", "GT", "LE",
];

// The `-(An)` mask is reversed (crates/top-m68000/src/execute/control.rs §5.3.8). Consecutive registers of one
// bank print as a range, `D0-D7/A0-A6`, as in the MC68000PRM register lists.
fn registers(mask: u16, pre: bool) -> String {
    let mask = if pre { mask.reverse_bits() } else { mask };
    let mut groups: Vec<String> = Vec::new();
    for (base, bank) in [(0, 'D'), (8, 'A')] {
        let mut n = 0;
        while n < 8 {
            if mask & (1 << (base + n)) == 0 {
                n += 1;
                continue;
            }
            let first = n;
            while n < 8 && mask & (1 << (base + n)) != 0 {
                n += 1;
            }
            groups.push(if n - first == 1 {
                format!("{bank}{first}")
            } else {
                format!("{bank}{first}-{bank}{}", n - 1)
            });
        }
    }
    if groups.is_empty() {
        "#0".into()
    } else {
        groups.join("/")
    }
}

fn conditional(
    pc: u32,
    word: u16,
    form: &M68kForm,
    cursor: &mut Cursor<'_>,
) -> Option<(String, String)> {
    let op = form.family;
    let size = form.size;
    let r = word & 7;
    let branch =
        |c: &mut Cursor<'_>, offset: i32| format!("${:06X}", c.relative(pc + 2, offset, 0xff_ffff));
    let mut mnemonic = op.to_string();
    let args = match op {
        _ if op.starts_with("Bcc") || matches!(op, "BRA" | "BSR") => {
            if op.starts_with("Bcc") {
                mnemonic = format!("B{}", CONDITIONS[usize::from((word >> 8) & 15)]);
            }
            let offset = if size == "B" {
                i32::from(i8::from_ne_bytes([word.to_be_bytes()[1]]))
            } else {
                i32::from(cursor.signed_word()?)
            };
            branch(cursor, offset)
        }
        "DBcc" | "Scc" => {
            mnemonic = format!(
                "{}{}",
                op.trim_end_matches("cc"),
                CONDITIONS[usize::from((word >> 8) & 15)]
            );
            if op == "Scc" {
                ea(cursor, form.ea, r, size)?
            } else {
                let d = cursor.signed_word()?;
                format!("D{r},{}", branch(cursor, d.into()))
            }
        }
        _ => unreachable!(),
    };
    Some((mnemonic, args))
}

/// Size of the instruction whose opcode was actually latched, in bytes.
#[must_use]
pub fn m68k_bytes(word: u16) -> u8 {
    opcode_form(word).bytes
}

fn opcode_form(word: u16) -> &'static M68kForm {
    static INDEX: &[u8; 131_072] = include_bytes!(concat!(env!("OUT_DIR"), "/decode.bin"));
    let index = usize::from(word) * 2;
    &M68K[usize::from(u16::from_le_bytes([INDEX[index], INDEX[index + 1]]))]
}

pub(super) fn instruction(pc: u32, cursor: &mut Cursor<'_>) -> Option<(&'static str, String)> {
    let word = cursor.word()?;
    let form = opcode_form(word);
    let text = match form.family {
        // Only $4AFC is the ILLEGAL instruction (crates/top-m68000/src/execute/mod.rs §5.2). Other unassigned
        // words and line-A/F words print as data, which reassembles to the same bytes.
        "ILLEGAL" if word == 0x4afc => "ILLEGAL".into(),
        "ILLEGAL" | "lineA" | "lineF" => format!("DC.W ${word:04X}"),
        _ => assembly(pc, word, form, cursor)?,
    };
    Some((form.name, text))
}

fn assembly(pc: u32, word: u16, form: &M68kForm, cursor: &mut Cursor<'_>) -> Option<String> {
    let (op, kind) = form.family.split_once('-').unwrap_or((form.family, ""));
    let r = word & 7;
    let d = (word >> 9) & 7;
    let quick = if d == 0 { 8 } else { d };
    let size = form.size;
    let operand = |cursor: &mut Cursor<'_>| ea(cursor, form.ea, r, size);
    let mut mnemonic = op.to_string();
    let args = match (op, kind) {
        _ if op.starts_with("Bcc") || matches!(op, "BRA" | "BSR" | "DBcc" | "Scc") => {
            let (name, args) = conditional(pc, word, form, cursor)?;
            mnemonic = name;
            args
        }
        ("MOVE", "USP") => {
            if word & 8 == 0 {
                format!("A{r},USP")
            } else {
                format!("USP,A{r}")
            }
        }
        ("MOVE" | "MOVEA", "") => {
            format!("{},{}", operand(cursor)?, ea(cursor, form.dst, d, size)?)
        }
        ("MOVEQ", _) => format!("#{},D{d}", i8::from_ne_bytes([word.to_be_bytes()[1]])),
        ("FROM", "SR") => {
            mnemonic = "MOVE".into();
            format!("SR,{}", operand(cursor)?)
        }
        ("TO", reg) => {
            mnemonic = "MOVE".into();
            format!("{},{reg}", operand(cursor)?)
        }
        (_, "CCR" | "SR") => format!("{},{kind}", immediate(cursor, size)?),
        ("ORI" | "ANDI" | "SUBI" | "ADDI" | "EORI" | "CMPI", _) => {
            format!("{},{}", immediate(cursor, size)?, operand(cursor)?)
        }
        ("ADDQ" | "SUBQ", _) => format!("#{quick},{}", operand(cursor)?),
        (_, "to-Dn") | ("CHK" | "MULS" | "MULU" | "DIVS" | "DIVU", _) => {
            format!("{},D{d}", operand(cursor)?)
        }
        (_, "from-Dn") => format!("D{d},{}", operand(cursor)?),
        ("LEA" | "ADDA" | "CMPA" | "SUBA", _) => format!("{},A{d}", operand(cursor)?),
        ("MOVEM", direction) => {
            let list = registers(cursor.word()?, form.ea == "pre");
            let mem = operand(cursor)?;
            if direction == "load" {
                format!("{mem},{list}")
            } else {
                format!("{list},{mem}")
            }
        }
        ("MOVEP", direction) => {
            let mem = ea(cursor, "disp", r, size)?;
            if direction == "load" {
                format!("{mem},D{d}")
            } else {
                format!("D{d},{mem}")
            }
        }
        ("BCHG" | "BTST" | "BCLR" | "BSET", source) => {
            let bit = if source == "reg" {
                format!("D{d}")
            } else {
                immediate(cursor, "B")?
            };
            format!("{bit},{}", operand(cursor)?)
        }
        ("ABCD" | "SBCD" | "ADDX" | "SUBX", "reg") => format!("D{r},D{d}"),
        (_, "pre") => format!("-(A{r}),-(A{d})"),
        ("CMPM", _) => format!("(A{r})+,(A{d})+"),
        (_, "imm") => format!("#{quick},D{r}"),
        (_, "reg") => format!("D{d},D{r}"),
        ("EXG8" | "EXG9" | "EXG17", _) => {
            mnemonic = "EXG".into();
            let first = if op == "EXG9" { 'A' } else { 'D' };
            let second = if op == "EXG8" { 'D' } else { 'A' };
            format!("{first}{d},{second}{r}")
        }
        ("SWAP" | "EXT", _) => format!("D{r}"),
        ("LINK", _) => format!("A{r},#{}", cursor.signed_word()?),
        ("UNLK", _) => format!("A{r}"),
        ("STOP", _) => immediate(cursor, "W")?,
        ("TRAP", _) => format!("#{}", word & 15),
        _ if !form.ea.is_empty() => operand(cursor)?,
        ("RESET" | "NOP" | "RTE" | "RTS" | "RTR" | "TRAPV", _) => String::new(),
        _ => unreachable!("unknown form {}", form.name),
    };
    if size != "-" && prints_size(op) {
        mnemonic.push('.');
        mnemonic.push_str(size);
    }
    if !args.is_empty() {
        mnemonic.push(' ');
        mnemonic.push_str(&args);
    }
    Some(mnemonic)
}

fn prints_size(op: &str) -> bool {
    !matches!(
        op,
        "JMP"
            | "JSR"
            | "PEA"
            | "LEA"
            | "SWAP"
            | "UNLK"
            | "MOVEQ"
            | "TAS"
            | "NBCD"
            | "ABCD"
            | "SBCD"
            | "EXG8"
            | "EXG9"
            | "EXG17"
            | "Scc"
            | "DBcc"
    )
}

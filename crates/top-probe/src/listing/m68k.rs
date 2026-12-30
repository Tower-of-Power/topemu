// SPDX-License-Identifier: MPL-2.0
//! Static 68000 operands (official, MC68000PRM addressing modes and
//! instruction definitions). PC-relative EAs use the extension address.
//! Branches use opcode PC + 2. Only a resolved odd target establishes a
//! taken-path address error. Memory bit operations select one byte, and
//! memory CLR reads before writing.
//!
//! Local references: `top-m68000/src/execute/mod.rs:208-210,481-515`,
//! `top-m68000/src/execute/data.rs:27-44,452-466,510-550`,
//! `top-m68000/src/lib.rs:35-58`.
use super::{Cpu, Cursor, M68K, Operands};
use crate::flow::{
    AccessRole::{self, AddressAnchor, Compare, ControlTarget, Read, ReadModifyWrite, Write},
    ControlFlow, EffectiveAddress as Ea, Index, Register, Update, Width,
};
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

fn width(size: &str) -> Width {
    match size {
        "B" => Width::Byte,
        "W" => Width::Word,
        "L" => Width::Long,
        _ => unreachable!("unsized operand"),
    }
}

fn literal(cursor: &mut Cursor<'_>, size: &str) -> Option<u32> {
    let high = u32::from(cursor.word()?);
    Some(match size {
        "L" => high << 16 | u32::from(cursor.word()?),
        "B" => high & 255,
        _ => high,
    })
}

fn format_literal(value: u32, size: &str) -> String {
    let digits = match size {
        "L" => 8,
        "B" => 2,
        _ => 4,
    };
    format!("#${value:0digits$X}")
}

fn immediate(cursor: &mut Cursor<'_>, size: &str) -> Option<String> {
    Some(format_literal(literal(cursor, size)?, size))
}

fn read_ea(cursor: &mut Cursor<'_>, mode: &str, r: u16, size: &str) -> Option<Ea> {
    let register = Register::Address(r);
    let base = cursor.address(Cpu::M68k);
    Some(match mode {
        "Dn" => Ea::Register(Register::Data(r)),
        "An" => Ea::Register(register),
        "ind" | "post" | "pre" | "disp" | "idx" | "pcDisp" | "pcIdx" => {
            let (displacement, index) = match mode {
                "idx" | "pcIdx" => {
                    let ext = cursor.word()?;
                    let n = (ext >> 12) & 7;
                    let index = Index {
                        register: if ext & 0x8000 == 0 {
                            Register::Data(n)
                        } else {
                            Register::Address(n)
                        },
                        width: if ext & 0x0800 == 0 {
                            Width::Word
                        } else {
                            Width::Long
                        },
                    };
                    (
                        i32::from(i8::from_ne_bytes([ext.to_be_bytes()[1]])),
                        Some(index),
                    )
                }
                "disp" | "pcDisp" => (i32::from(cursor.signed_word()?), None),
                _ => (0, None),
            };
            if matches!(mode, "pcDisp" | "pcIdx") {
                Ea::Relative {
                    base: cursor.relative(base, displacement, Cpu::M68k.mask()),
                    displacement,
                    index,
                }
            } else {
                let update = match mode {
                    "pre" => Update::PreDecrement,
                    "post" => Update::PostIncrement,
                    _ => Update::None,
                };
                Ea::Indirect {
                    register,
                    displacement,
                    index,
                    update,
                }
            }
        }
        "absW" => {
            let short = cursor.signed_word()?;
            let raw = u32::from(u16::from_be_bytes(short.to_be_bytes()));
            let address = u32::from_be_bytes(i32::from(short).to_be_bytes()) & Cpu::M68k.mask();
            Ea::Absolute { raw, address }
        }
        "absL" => {
            let raw = literal(cursor, "L")?;
            Ea::Absolute {
                raw,
                address: raw & Cpu::M68k.mask(),
            }
        }
        "imm" => Ea::Immediate(literal(cursor, size)?),
        _ => unreachable!("unknown extract EA {mode}"),
    })
}

fn format_index(index: Index) -> String {
    let (bank, n) = match index.register {
        Register::Data(n) => ('D', n),
        Register::Address(n) => ('A', n),
        _ => unreachable!(),
    };
    let width = if index.width == Width::Word { 'W' } else { 'L' };
    format!("{bank}{n}.{width}")
}

fn ea(cursor: &mut Cursor<'_>, mode: &str, r: u16, size: &str) -> Option<String> {
    Some(match read_ea(cursor, mode, r, size)? {
        Ea::Register(Register::Data(_)) => format!("D{r}"),
        Ea::Register(Register::Address(_)) => format!("A{r}"),
        Ea::Indirect {
            displacement,
            index,
            ..
        } => match mode {
            "ind" => format!("(A{r})"),
            "post" => format!("(A{r})+"),
            "pre" => format!("-(A{r})"),
            "disp" => format!("({displacement},A{r})"),
            _ => format!("({displacement},A{r},{})", format_index(index?)),
        },
        Ea::Relative {
            base, index: None, ..
        } => format!("(${base:06X},PC)"),
        Ea::Relative {
            base,
            index: Some(index),
            ..
        } => format!("(${base:06X},PC,{})", format_index(index)),
        Ea::Absolute { raw, .. } if mode == "absW" => format!("${raw:04X}.W"),
        Ea::Absolute { raw, .. } => format!("${raw:08X}.L"),
        Ea::Immediate(value) => format_literal(value, size),
        _ => unreachable!(),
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
            let offset = branch_offset(cursor, word, size)?;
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

/// Facts fold (An) and (0,An) together. Recover the encoded mode for
/// clients that explicitly request displacement operands. Only MOVE can
/// have two independent effective addresses, and its destination is always a write.
pub(crate) fn is_displacement(bytes: &[u8], role: AccessRole) -> bool {
    let [hi, lo, ..] = bytes else { return false };
    let form = opcode_form(u16::from_be_bytes([*hi, *lo]));
    if role == Write && !form.dst.is_empty() {
        form.dst == "disp"
    } else {
        form.ea == "disp" || form.family.starts_with("MOVEP-")
    }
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

fn branch_offset(cursor: &mut Cursor<'_>, word: u16, size: &str) -> Option<i32> {
    Some(if size == "B" {
        i32::from(i8::from_ne_bytes([word.to_be_bytes()[1]]))
    } else {
        i32::from(cursor.signed_word()?)
    })
}

fn role(op: &str, kind: &str) -> AccessRole {
    match (op, kind) {
        ("LEA" | "PEA", _) => AddressAnchor,
        ("JMP" | "JSR", _) => ControlTarget,
        ("CMP" | "CMPA" | "CMPI" | "CHK" | "TST", _) => Compare,
        ("MOVEM" | "MOVEP", "store") => Write,
        // A memory Scc or MOVE from SR also reads the old destination
        // (m68000.extract.json:1506,1652). A Dn destination has no dummy read.
        (_, "from-Dn" | "mem")
        | (
            "CLR" | "NEG" | "NEGX" | "NOT" | "NBCD" | "TAS" | "Scc" | "FROM" | "BCHG" | "BCLR"
            | "BSET" | "ADDQ" | "SUBQ" | "ADDI" | "SUBI" | "ANDI" | "ORI" | "EORI",
            _,
        ) => ReadModifyWrite,
        _ => Read,
    }
}

fn branch(
    c: &mut Cursor<'_>,
    operands: &mut Operands,
    word: u16,
    form: &M68kForm,
) -> Option<ControlFlow> {
    let op = form.family;
    let base = c.address(Cpu::M68k);
    let displacement = branch_offset(c, word, form.size)?;
    let relative = Ea::Relative {
        base: base.wrapping_add_signed(displacement) & Cpu::M68k.mask(),
        displacement,
        index: None,
    };
    if op == "DBcc" {
        // DBT can never take the branch or decrement its counter.
        if word & 0x0f00 == 0 {
            return Some(ControlFlow::Fallthrough);
        }
        operands.add(
            Ea::Register(Register::Data(word & 7)),
            Width::Word,
            ReadModifyWrite,
        );
    }
    operands.add(relative, width(form.size), ControlTarget);
    let target = relative.m68k_target();
    Some(if op == "BSR" {
        ControlFlow::Call {
            target,
            conditional: false,
        }
    } else {
        ControlFlow::Branch {
            target,
            conditional: op != "BRA",
        }
    })
}

pub(super) fn facts(c: &mut Cursor<'_>, operands: &mut Operands) -> Option<ControlFlow> {
    let word = c.word()?;
    let form = opcode_form(word);
    let (op, kind) = form.family.split_once('-').unwrap_or((form.family, ""));
    let r = word & 7;
    let d = (word >> 9) & 7;
    let size = form.size;
    if op.starts_with("Bcc") || matches!(op, "BRA" | "BSR" | "DBcc") {
        return branch(c, operands, word, form);
    }

    // Consume every leading extension before computing the EA's PC base.
    match (op, kind) {
        ("ORI" | "ANDI" | "SUBI" | "ADDI" | "EORI" | "CMPI" | "STOP" | "LINK", _) => {
            let size = if op == "STOP" { "W" } else { size };
            operands.add(Ea::Immediate(literal(c, size)?), width(size), Read);
        }
        ("BCHG" | "BTST" | "BCLR" | "BSET", "imm") => {
            operands.add(Ea::Immediate(literal(c, "B")?), Width::Byte, Read);
        }
        ("MOVEM", _) => {
            c.word()?;
        }
        ("MOVEP", _) => operands.add(read_ea(c, "disp", r, size)?, width(size), role(op, kind)),
        (_, "pre") => {
            operands.add(read_ea(c, "pre", r, size)?, width(size), Read);
            operands.add(read_ea(c, "pre", d, size)?, width(size), ReadModifyWrite);
        }
        ("CMPM", _) => {
            for reg in [r, d] {
                operands.add(read_ea(c, "post", reg, size)?, width(size), Compare);
            }
        }
        _ => {}
    }
    if !form.ea.is_empty() {
        let ea = read_ea(c, form.ea, r, size)?;
        let access = match (op, form.ea) {
            ("Scc" | "FROM" | "CLR", "Dn") => Write,
            _ => role(op, kind),
        };
        operands.add(ea, width(size), access);
        if !form.dst.is_empty() {
            operands.add(read_ea(c, form.dst, d, size)?, width(size), Write);
        }
        if op == "JSR" || op == "JMP" {
            let target = ea.m68k_target();
            return Some(if op == "JSR" {
                ControlFlow::Call {
                    target,
                    conditional: false,
                }
            } else {
                ControlFlow::Jump {
                    target,
                    conditional: false,
                }
            });
        }
    }
    Some(match op {
        "RTE" | "RTR" | "RTS" => ControlFlow::Return { conditional: false },
        "STOP" => ControlFlow::Stop,
        "TRAP" => ControlFlow::Trap {
            vector: 32 + (word.to_be_bytes()[1] & 15),
            conditional: false,
        },
        "TRAPV" => ControlFlow::Trap {
            vector: 7,
            conditional: true,
        },
        "CHK" => ControlFlow::Trap {
            vector: 6,
            conditional: true,
        },
        "DIVU" | "DIVS" => ControlFlow::Trap {
            vector: 5,
            conditional: true,
        },
        "ILLEGAL" => ControlFlow::Vector(4),
        "lineA" => ControlFlow::Vector(10),
        "lineF" => ControlFlow::Vector(11),
        _ => ControlFlow::Fallthrough,
    })
}

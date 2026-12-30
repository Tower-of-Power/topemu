// SPDX-License-Identifier: MPL-2.0
//! SSP1601 static listings. PCs, branch destinations and RAM offsets count
//! words. The chip's canonical decoder supplies forms and extension lengths.
//!
//! 1. `ldd` denotes a direct RAM transfer. Pointer updates use +! for plain
//!    increment, -/+ for modulo steps. r3/r7 encode a short cell selector.
//! 2. PM names identify selectors, independent of the current ST pin routing.
//!    No listing reads a port or predicts whether a condition passes.
//! 3. Unknown forms stay data (U-0190). Keep the extension of a branch with
//!    an unknown condition so the following PC stays aligned (U-0191).
//!
//! References (consensus for canonical encodings, unknowns as above):
//! `crates/top-svp/src/lib.rs:57-151,245-291` and
//! `crates/top-svp/src/dsp.rs:120-157,274-291,1211-1227,1250-1275`.

use alloc::{format, string::String};
use top_core::ssp1601_decode::{Alu, Destination, Mac, Modify, Op, Operand};

#[derive(Debug, Eq, PartialEq)]
pub struct Row {
    pub pc: u16,
    pub opcode: u16,
    pub extension: Option<u16>,
    pub instruction: String,
    /// Static destination of a recognized branch, call or immediate PC load.
    pub target: Option<u16>,
}

/// Decode one instruction from big-endian bytes. A partial word or missing
/// extension leaves the entire instruction incomplete.
#[must_use]
pub fn decode(pc: u16, bytes: &[u8]) -> Option<Row> {
    let mut words = bytes
        .chunks_exact(2)
        .map(|w| u16::from_be_bytes([w[0], w[1]]));
    decode_words(pc, words.next()?, || words.next())
}

/// Walk complete instructions using only the supplied storage snapshot.
/// Fetches wrap like the 16-bit PC. Stop on the first unavailable word.
pub fn listing(
    mut pc: u16,
    rows: usize,
    word: impl Fn(u16) -> Option<u16>,
) -> impl Iterator<Item = Row> {
    (0..rows).map_while(move |_| {
        let row = decode_words(pc, word(pc)?, || word(pc.wrapping_add(1)))?;
        pc = pc.wrapping_add(if row.extension.is_some() { 2 } else { 1 });
        Some(row)
    })
}

fn decode_words(pc: u16, opcode: u16, next: impl FnOnce() -> Option<u16>) -> Option<Row> {
    let op = Op::decode(opcode);
    let extension = if op.has_extension() {
        Some(next()?)
    } else {
        None
    };
    let mut target = None;
    let data = || match extension {
        Some(word) => format!("dc.w ${opcode:04X},${word:04X}"),
        None => format!("dc.w ${opcode:04X}"),
    };
    let instruction = match op {
        Op::Load(Operand::Reg(0), Destination::Reg(0)) => "nop".into(),
        Op::Load(Operand::Reg(5), Destination::Reg(6)) => "ret".into(),
        Op::LoadProduct => "ld a,p".into(),
        Op::Load(src, dst) => {
            if matches!(dst, Destination::Reg(6)) {
                target = extension;
            }
            let name = match (src, dst) {
                (Operand::Extension | Operand::Imm(_), _) => "ldi",
                (Operand::Ram(_), _) | (_, Destination::Ram(_)) => "ldd",
                _ => "ld",
            };
            let dst = match dst {
                Destination::Reg(r) => Operand::Reg(r),
                Destination::Indirect(p) => Operand::Indirect(p),
                Destination::Pointer(p) => Operand::Pointer(p),
                Destination::Ram(a) => Operand::Ram(a),
            };
            format!("{name} {},{}", operand(dst, None), operand(src, extension))
        }
        Op::Alu(alu, src) => {
            let name = match alu {
                Alu::Add => "add",
                Alu::Sub => "sub",
                Alu::Cmp => "cmp",
                Alu::And => "and",
                Alu::Or => "or",
                Alu::Xor => "eor",
            };
            format!("{name} a,{}", operand(src, extension))
        }
        Op::Mac(mac) => {
            let name = match mac {
                Mac::Add => "mpya",
                Mac::Sub => "mpys",
                Mac::Clear => "mld",
            };
            let lo = opcode.to_le_bytes()[0];
            format!("{name} {},{}", indirect(lo & 15), indirect(16 | (lo >> 4)))
        }
        Op::Branch { call } => match condition(opcode) {
            Some(cond) => {
                let name = if call { "call" } else { "bra" };
                target = extension;
                format!("{name} {cond}${:04X}", extension?)
            }
            None => data(),
        },
        Op::Modify(op) => match condition(opcode) {
            Some(cond) => {
                let action = match op {
                    Modify::Asr => "asr",
                    Modify::Shl => "shl",
                    Modify::Neg => "neg",
                    Modify::Abs => "abs",
                };
                format!("mod {cond}{action}")
            }
            None => data(),
        },
        Op::Flags { mask, set } => {
            let flags = match mask {
                0x1000 => "l",
                0x0080 => "ie",
                0x0100 => "op",
                _ => "l+ie+op",
            };
            format!("mod f,{flags}={}", u8::from(set))
        }
        Op::Unresolved => data(),
    };
    Some(Row {
        pc,
        opcode,
        extension,
        instruction,
        target,
    })
}

fn condition(opcode: u16) -> Option<String> {
    let expected = (opcode >> 8) & 1;
    let flag = match (opcode >> 4) & 15 {
        0 if expected == 0 => return Some(String::new()),
        // The F=1 interpretation depends on the selected hardware hypothesis.
        0 => "cond0",
        2 => "usr0",
        3 => "usr1",
        4 => "l",
        5 => "z",
        6 => "ov",
        7 => "n",
        _ => return None,
    };
    Some(format!("{flag}={expected},"))
}

fn indirect(encoded: u8) -> String {
    let r = (encoded & 3) | ((encoded & 16) >> 2);
    let m = usize::from((encoded >> 2) & 3);
    if r & 3 == 3 {
        format!("(r{r}|{m})")
    } else {
        format!("(r{r}{})", ["", "+!", "-", "+"][m])
    }
}

fn operand(src: Operand, extension: Option<u16>) -> String {
    const REG: [&str; 16] = [
        "-", "x", "y", "a", "st", "stack", "pc", "p", "pm0", "pm1", "pm2", "pm3", "pm4", "ext5",
        "pmc", "al",
    ];
    match src {
        Operand::Reg(r) => REG[usize::from(r)].into(),
        Operand::Pointer(p) => format!("r{p}"),
        Operand::Indirect(p) => indirect(p),
        Operand::Ram(a) => format!("(${a:03X})"),
        Operand::Extension => format!(
            "#${:04X}",
            extension.expect("extension fetched with opcode")
        ),
        Operand::Program(p) => format!("({})", indirect(p)),
        Operand::AtAh => "(ah)".into(),
        Operand::Imm(i) => format!("#${i:02X}"),
    }
}

#[cfg(test)]
mod tests;

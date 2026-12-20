// SPDX-License-Identifier: MPL-2.0
//! Hitachi HG51B169 (`Cx4`) 16-bit instruction disassembler (`cx4.rs` note 1).

use alloc::{format, string::String};

use crate::alu::CONSTANTS;

/// Format an operand selector (`$00..=$7F`) for disassembly output.
#[must_use]
pub fn selector_name(sel: u8) -> String {
    match sel & 0x7F {
        0x00 => String::from("A"),
        0x01 => String::from("MULH"),
        0x02 => String::from("MULL"),
        0x03 => String::from("MDR"),
        0x08 => String::from("ROM"),
        0x0C => String::from("RAM"),
        0x13 => String::from("MAR"),
        0x1C => String::from("DPR"),
        0x20 => String::from("PC"),
        0x28 => String::from("P"),
        0x2E => String::from("RDROM_BUS"),
        0x2F => String::from("RDRAM_BUS"),
        s @ 0x50..=0x5F => {
            let val = CONSTANTS[usize::from(s - 0x50)];
            format!("#${val:06X}")
        }
        s @ 0x60..=0x7F => format!("R{}", s & 0x0F),
        s => format!("S${s:02X}"),
    }
}

const fn shift_suffix(sub: u8) -> &'static str {
    match sub & 3 {
        0 => "",
        1 => "<<1",
        2 => "<<8",
        _ => "<<16",
    }
}

const fn lane_name(sub: u8) -> Option<&'static str> {
    match sub & 3 {
        0 => Some("L"),
        1 => Some("M"),
        2 => Some("H"),
        _ => None,
    }
}

fn format_branch(mnemonic: &str, sub: u8, imm8: u8) -> String {
    if sub == 0 {
        format!("{mnemonic} ${imm8:02X}")
    } else {
        format!("{mnemonic} P:${imm8:02X}")
    }
}

fn format_alu(mnemonic: &str, sub: u8, is_imm: bool, imm8: u8) -> String {
    let sfx = shift_suffix(sub);
    if is_imm {
        format!("{mnemonic} A{sfx}, #${imm8:02X}")
    } else {
        let src = selector_name(imm8 & 0x7F);
        format!("{mnemonic} A{sfx}, {src}")
    }
}

fn format_shift(mnemonic: &str, is_imm: bool, imm8: u8) -> String {
    if is_imm {
        format!("{mnemonic} A, #${imm8:02X}")
    } else {
        let src = selector_name(imm8 & 0x7F);
        format!("{mnemonic} A, {src}")
    }
}

fn disassemble_low(word: u16, family: u16, sub: u8, imm8: u8, reg: u8) -> String {
    let imm10 = word & 0x03FF;
    match family {
        0x0000 => String::from("NOP"),
        0x0800 => format_branch("JMP", sub, imm8),
        0x0C00 => format_branch("JEQ", sub, imm8),
        0x1000 => format_branch("JCS", sub, imm8),
        0x1400 => format_branch("JMI", sub, imm8),
        0x1800 => format_branch("JVS", sub, imm8),
        0x1C00 => String::from("WAIT"),
        0x2400 => {
            let flag = match sub {
                0 => "V",
                1 => "C",
                2 => "Z",
                _ => "N",
            };
            let expect = imm8 & 1;
            format!("SKIP {flag}={expect}")
        }
        0x2800 => format_branch("CALL", sub, imm8),
        0x2C00 => format_branch("CEQ", sub, imm8),
        0x3000 => format_branch("CCS", sub, imm8),
        0x3400 => format_branch("CMI", sub, imm8),
        0x3800 => format_branch("CVS", sub, imm8),
        0x3C00 => String::from("RET"),
        0x4000 => String::from("INC MAR"),
        0x4800 => format_alu("CMPR", sub, false, imm8),
        0x4C00 => format_alu("CMPR", sub, true, imm8),
        0x5000 => format_alu("CMP", sub, false, imm8),
        0x5400 => format_alu("CMP", sub, true, imm8),
        0x5800 => match sub {
            1 => String::from("SXB A"),
            2 => String::from("SXW A"),
            _ => format!("NOP (${word:04X})"),
        },
        0x6000 | 0x6400 => {
            let dst = match sub {
                0 => "A",
                1 => "MDR",
                2 => "MAR",
                _ => "P",
            };
            if family == 0x6400 {
                format!("LD {dst}, #${imm8:02X}")
            } else {
                let src = selector_name(reg);
                format!("LD {dst}, {src}")
            }
        }
        0x6800 => match lane_name(sub) {
            Some(lane) => format!("RDRAM {lane}, (A)"),
            None => format!("NOP (${word:04X})"),
        },
        0x6C00 => match lane_name(sub) {
            Some(lane) => format!("RDRAM {lane}, (DPR+#${imm8:02X})"),
            None => format!("NOP (${word:04X})"),
        },
        0x7000 => String::from("RDROM (A)"),
        0x7400 => format!("RDROM #${imm10:03X}"),
        0x7C00 => match sub {
            0 => format!("LDPL #${imm8:02X}"),
            1 => format!("LDPH #${:02X}", imm8 & 0x7F),
            _ => format!("NOP (${word:04X})"),
        },
        _ => format!("NOP (${word:04X})"),
    }
}

fn disassemble_high(word: u16, family: u16, sub: u8, imm8: u8, reg: u8) -> String {
    match family {
        0x8000 => format_alu("ADD", sub, false, imm8),
        0x8400 => format_alu("ADD", sub, true, imm8),
        0x8800 => format_alu("SUBR", sub, false, imm8),
        0x8C00 => format_alu("SUBR", sub, true, imm8),
        0x9000 => format_alu("SUB", sub, false, imm8),
        0x9400 => format_alu("SUB", sub, true, imm8),
        0x9800 => format_shift("MUL", false, imm8),
        0x9C00 => format_shift("MUL", true, imm8),
        0xA000 => format_alu("XNOR", sub, false, imm8),
        0xA400 => format_alu("XNOR", sub, true, imm8),
        0xA800 => format_alu("XOR", sub, false, imm8),
        0xAC00 => format_alu("XOR", sub, true, imm8),
        0xB000 => format_alu("AND", sub, false, imm8),
        0xB400 => format_alu("AND", sub, true, imm8),
        0xB800 => format_alu("OR", sub, false, imm8),
        0xBC00 => format_alu("OR", sub, true, imm8),
        0xC000 => format_shift("SHR", false, imm8),
        0xC400 => format_shift("SHR", true, imm8),
        0xC800 => format_shift("ASR", false, imm8),
        0xCC00 => format_shift("ASR", true, imm8),
        0xD000 => format_shift("ROR", false, imm8),
        0xD400 => format_shift("ROR", true, imm8),
        0xD800 => format_shift("SHL", false, imm8),
        0xDC00 => format_shift("SHL", true, imm8),
        0xE000 => {
            let dst = selector_name(reg);
            match sub {
                0 => format!("ST {dst}, A"),
                1 => format!("ST {dst}, MDR"),
                _ => format!("NOP (${word:04X})"),
            }
        }
        0xE800 => match lane_name(sub) {
            Some(lane) => format!("WRRAM (A), {lane}"),
            None => format!("NOP (${word:04X})"),
        },
        0xEC00 => match lane_name(sub) {
            Some(lane) => format!("WRRAM (DPR+#${imm8:02X}), {lane}"),
            None => format!("NOP (${word:04X})"),
        },
        0xF000 => format!("SWAP A, R{}", imm8 & 0x0F),
        0xFC00 => String::from("HALT"),
        _ => format!("NOP (${word:04X})"),
    }
}

/// Disassemble one 16-bit little-endian HG51B169 instruction word.
#[must_use]
pub fn disassemble(word: u16) -> String {
    let family = word & 0xFC00;
    let [imm8, hi] = word.to_le_bytes();
    let sub = hi & 0x03;
    let reg = imm8 & 0x7F;
    if family < 0x8000 {
        disassemble_low(word, family, sub, imm8, reg)
    } else {
        disassemble_high(word, family, sub, imm8, reg)
    }
}

/// Disassemble 2 little-endian instruction bytes into an HG51B169 mnemonic.
#[must_use]
pub fn disassemble_bytes(bytes: &[u8]) -> Option<String> {
    let &[lo, hi] = bytes.get(..2)? else {
        return None;
    };
    Some(disassemble(u16::from_le_bytes([lo, hi])))
}

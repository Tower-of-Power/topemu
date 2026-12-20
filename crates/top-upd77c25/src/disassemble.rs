// SPDX-License-Identifier: MPL-2.0
//! Disassembly and canonical 24-bit word packing for NEC uPD7725 / uPD96050
//! instructions.

use alloc::{format, string::String};

use crate::Variant;

/// Pack a 24-bit instruction word into 3 canonical little-endian bytes.
#[must_use]
pub const fn pack_program_word(word: u32) -> [u8; 3] {
    let [b0, b1, b2, _] = word.to_le_bytes();
    [b0, b1, b2]
}

/// Unpack 3 canonical little-endian bytes into a 24-bit instruction word.
#[must_use]
pub const fn unpack_program_word(bytes: [u8; 3]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

/// Disassemble one 24-bit instruction word located at `pc` for `variant`.
#[must_use]
pub fn disassemble(variant: Variant, pc: u16, opcode: u32) -> String {
    let word = opcode & 0x00FF_FFFF;
    let class = (word >> 22) & 0x03;
    match class {
        0 => disassemble_op_rt(word, false),
        1 => disassemble_op_rt(word, true),
        2 => disassemble_jp(variant, pc, word),
        _ => disassemble_ld(word),
    }
}

/// Decode 3 canonical little-endian bytes at `pc` and disassemble them.
#[must_use]
pub fn disassemble_bytes(variant: Variant, pc: u16, bytes: &[u8]) -> Option<String> {
    if bytes.len() < 3 {
        return None;
    }
    let word = unpack_program_word([bytes[0], bytes[1], bytes[2]]);
    Some(disassemble(variant, pc, word))
}

fn disassemble_ld(word: u32) -> String {
    let [b0, b1, ..] = (word >> 6).to_le_bytes();
    let imm = u16::from_le_bytes([b0, b1]);
    let dst = dst_name((word & 0x0F).to_le_bytes()[0]);
    format!("LD {dst}, #${imm:04X}")
}

fn disassemble_jp(variant: Variant, pc: u16, word: u32) -> String {
    let brch = u16::from_le_bytes([
        ((word >> 13) & 0xFF).to_le_bytes()[0],
        ((word >> 21) & 0x01).to_le_bytes()[0],
    ]);
    let na = crate::alu::low16((word >> 2) & 0x07FF);
    let bank = crate::alu::low16((word & 0x03) << 11);
    let mask = variant.prog_mask();
    let advanced_pc = pc.wrapping_add(1) & mask;

    if brch == 0x000 {
        return String::from("JMP SO");
    }
    if brch == 0x100 {
        let target = (bank | na) & mask;
        return format!("JMP ${target:04X}");
    }
    if brch == 0x101 {
        let target = (0x2000 | bank | na) & mask;
        return format!("JMP ${target:04X}");
    }
    if brch == 0x140 {
        let target = (bank | na) & mask;
        return format!("CALL ${target:04X}");
    }
    if brch == 0x141 {
        let target = (0x2000 | bank | na) & mask;
        return format!("CALL ${target:04X}");
    }

    let target = ((advanced_pc & 0x2000) | bank | na) & mask;
    let mnemonic = match brch {
        0x080 => "JNCA",
        0x082 => "JCA",
        0x084 => "JNCB",
        0x086 => "JCB",
        0x088 => "JNZA",
        0x08A => "JZA",
        0x08C => "JNZB",
        0x08E => "JZB",
        0x090 => "JNOVA0",
        0x092 => "JOVA0",
        0x094 => "JNOVB0",
        0x096 => "JOVB0",
        0x098 => "JNOVA1",
        0x09A => "JOVA1",
        0x09C => "JNOVB1",
        0x09E => "JOVB1",
        0x0A0 => "JNSA0",
        0x0A2 => "JSA0",
        0x0A4 => "JNSB0",
        0x0A6 => "JSB0",
        0x0A8 => "JNSA1",
        0x0AA => "JSA1",
        0x0AC => "JNSB1",
        0x0AE => "JSB1",
        0x0B0 => "JDPL0",
        0x0B1 => "JDPLN0",
        0x0B2 => "JDPLF",
        0x0B3 => "JDPLNF",
        0x0B4 => "JNSIAK",
        0x0B6 => "JSIAK",
        0x0B8 => "JNSOAK",
        0x0BA => "JSOAK",
        0x0BC => "JNRQM",
        0x0BE => "JRQM",
        _ => return format!("JP(${brch:03X}) ${target:04X}"),
    };
    format!("{mnemonic} ${target:04X}")
}

fn disassemble_op_rt(word: u32, is_rt: bool) -> String {
    let p_sel = ((word >> 20) & 0x03).to_le_bytes()[0];
    let alu = ((word >> 16) & 0x0F).to_le_bytes()[0];
    let asl = ((word >> 15) & 0x01) != 0;
    let dpl = ((word >> 13) & 0x03).to_le_bytes()[0];
    let dphm = ((word >> 9) & 0x0F).to_le_bytes()[0];
    let rpdcr = ((word >> 8) & 0x01) != 0;
    let src = ((word >> 4) & 0x0F).to_le_bytes()[0];
    let dst = (word & 0x0F).to_le_bytes()[0];

    let acc = if asl { "B" } else { "A" };
    let rhs = match p_sel {
        0 => "RAM",
        1 => "IDB",
        2 => "M",
        _ => "N",
    };

    let mut out = String::new();
    match alu {
        0x0 => {}
        0x1 => push_part(&mut out, &format!("OR {acc}, {rhs}")),
        0x2 => push_part(&mut out, &format!("AND {acc}, {rhs}")),
        0x3 => push_part(&mut out, &format!("XOR {acc}, {rhs}")),
        0x4 => push_part(&mut out, &format!("SUB {acc}, {rhs}")),
        0x5 => push_part(&mut out, &format!("ADD {acc}, {rhs}")),
        0x6 => push_part(&mut out, &format!("SBB {acc}, {rhs}")),
        0x7 => push_part(&mut out, &format!("ADC {acc}, {rhs}")),
        0x8 => push_part(&mut out, &format!("DEC {acc}")),
        0x9 => push_part(&mut out, &format!("INC {acc}")),
        0xA => push_part(&mut out, &format!("CMP {acc}")),
        0xB => push_part(&mut out, &format!("SHR1 {acc}")),
        0xC => push_part(&mut out, &format!("SHL1 {acc}")),
        0xD => push_part(&mut out, &format!("SHL2 {acc}")),
        0xE => push_part(&mut out, &format!("SHL4 {acc}")),
        _ => push_part(&mut out, &format!("XCHG {acc}")),
    }

    if dst != 0 || src == 0x8 {
        push_part(
            &mut out,
            &format!("MOV {}, {}", dst_name(dst), src_name(src)),
        );
    }

    if dst != 0x4 {
        match dpl {
            1 => push_part(&mut out, "DP++"),
            2 => push_part(&mut out, "DP--"),
            3 => push_part(&mut out, "DP=0"),
            _ => {}
        }
        if dphm != 0 {
            let mask = u16::from(dphm) << 4;
            push_part(&mut out, &format!("DP^=${mask:02X}"));
        }
    }

    if dst != 0x5 && rpdcr {
        push_part(&mut out, "RP--");
    }

    if is_rt {
        push_part(&mut out, "RET");
    }

    if out.is_empty() {
        out.push_str("NOP");
    }
    out
}

fn push_part(out: &mut String, part: &str) {
    if !out.is_empty() {
        out.push_str("; ");
    }
    out.push_str(part);
}

const fn src_name(src: u8) -> &'static str {
    match src & 0x0F {
        0x0 => "TRB",
        0x1 => "A",
        0x2 => "B",
        0x3 => "TR",
        0x4 => "DP",
        0x5 => "RP",
        0x6 => "ROM",
        0x7 => "SGN",
        0x8 => "DR",
        0x9 => "DRNF",
        0xA => "SR",
        0xB => "SIM",
        0xC => "SIL",
        0xD => "K",
        0xE => "L",
        _ => "RAM",
    }
}

const fn dst_name(dst: u8) -> &'static str {
    match dst & 0x0F {
        0x0 => "NON",
        0x1 => "A",
        0x2 => "B",
        0x3 => "TR",
        0x4 => "DP",
        0x5 => "RP",
        0x6 => "DR",
        0x7 => "SR",
        0x8 => "SOL",
        0x9 => "SOM",
        0xA => "K",
        0xB => "KLR",
        0xC => "KLM",
        0xD => "L",
        0xE => "TRB",
        _ => "RAM",
    }
}

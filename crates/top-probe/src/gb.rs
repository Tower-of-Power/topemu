// SPDX-License-Identifier: MPL-2.0
//! Bank-aware Sharp SM83 disassembler for Game Boy and Game Boy Color (`#819`).
//!
//! Decodes all 256 base opcodes and all 256 `$CB`-prefixed opcodes from a
//! side-effect-free byte snapshot, following the instruction table in
//! `crates/top-sm83/src/lib.rs` (§1). Addresses are formatted canonically as
//! `BB:AAAA` across ROM0, switchable ROMX, VRAM, SRAM, WRAM0, WRAMX, OAM,
//! I/O, HRAM, IE, and the boot ROM overlay.

use alloc::{format, string::String, vec::Vec};
use top_core::{
    System,
    gb::{Gb, GbBankedAddress, GbDebugExt, GbExt, GbMemoryRegion},
};

const R8: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
const RP: [&str; 4] = ["BC", "DE", "HL", "SP"];
const RP_STK: [&str; 4] = ["BC", "DE", "HL", "AF"];
const CC: [&str; 4] = ["NZ", "Z", "NC", "C"];
const ALU_NAMES: [&str; 8] = ["ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP"];
const CB_ROT: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SWAP", "SRL"];

/// Control-flow classification of an SM83 instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sm83Flow {
    Plain,
    Call,
    Return,
    Jump,
    Branch,
    Halt,
    Stop,
    Lock,
}

/// Decoded SM83 instruction independent of live board state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedSm83 {
    pub pc: u16,
    pub next_pc: u16,
    pub bytes: Vec<u8>,
    pub mnemonic: &'static str,
    pub text: String,
    pub target: Option<u16>,
    pub flow: Sm83Flow,
    pub documented: bool,
}

/// Bank-qualified SM83 disassembly row with canonical `BB:AAAA` address formatting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbDisassembled {
    pub address: GbBankedAddress,
    pub formatted_address: String,
    pub pc: u16,
    pub next_pc: u16,
    pub bytes: Vec<u8>,
    pub mnemonic: &'static str,
    pub text: String,
    pub target: Option<u16>,
    pub flow: Sm83Flow,
    pub documented: bool,
}

/// Format a [`GbBankedAddress`] canonically as `BB:AAAA` (or `BBB:AAAA` for banks > `$FF`).
#[must_use]
pub fn format_banked_address(address: GbBankedAddress) -> String {
    format!("{address}")
}

/// Parse either a banked address (`BB:AAAA`, `$02:$4000`, `0x02:0x4000`) or a flat
/// 16-bit address (`$0150`, `0x0150`, `0150`).
#[must_use]
pub fn parse_banked_address(text: &str) -> Option<(Option<u16>, u16)> {
    let trimmed = text.trim();
    if let Some((bank_str, addr_str)) = trimmed.split_once(':') {
        let bank = parse_hex_u16(bank_str.trim())?;
        let addr = parse_hex_u16(addr_str.trim())?;
        Some((Some(bank), addr))
    } else {
        let addr = parse_hex_u16(trimmed)?;
        Some((None, addr))
    }
}

fn parse_hex_u16(text: &str) -> Option<u16> {
    let hex = text
        .strip_prefix('$')
        .or_else(|| text.strip_prefix("0x"))
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if hex.is_empty() {
        return None;
    }
    u16::from_str_radix(hex, 16).ok()
}

/// Return the instruction byte length (1..=3) given its leading opcode byte.
#[must_use]
pub const fn instruction_len(opcode: u8) -> u8 {
    match opcode {
        0x01 | 0x08 | 0x11 | 0x21 | 0x31 | 0xc2 | 0xc3 | 0xc4 | 0xca | 0xcc | 0xcd | 0xd2
        | 0xd4 | 0xda | 0xdc | 0xea | 0xfa => 3,
        0x06 | 0x0e | 0x10 | 0x16 | 0x18 | 0x1e | 0x20 | 0x26 | 0x28 | 0x2e | 0x30 | 0x36
        | 0x38 | 0x3e | 0xc6 | 0xcb | 0xce | 0xd6 | 0xde | 0xe0 | 0xe6 | 0xe8 | 0xee | 0xf0
        | 0xf6 | 0xf8 | 0xfe => 2,
        _ => 1,
    }
}

/// Return the control-flow class of a base SM83 opcode.
#[must_use]
pub const fn flow_of(opcode: u8) -> Sm83Flow {
    match opcode {
        0xcd | 0xc4 | 0xcc | 0xd4 | 0xdc | 0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7
        | 0xff => Sm83Flow::Call,
        0xc9 | 0xd9 | 0xc0 | 0xc8 | 0xd0 | 0xd8 => Sm83Flow::Return,
        0xc3 | 0xc2 | 0xca | 0xd2 | 0xda | 0xe9 => Sm83Flow::Jump,
        0x18 | 0x20 | 0x28 | 0x30 | 0x38 => Sm83Flow::Branch,
        0x76 => Sm83Flow::Halt,
        0x10 => Sm83Flow::Stop,
        0xd3 | 0xdb | 0xdd | 0xe3 | 0xe4 | 0xeb | 0xec | 0xed | 0xf4 | 0xfc | 0xfd => {
            Sm83Flow::Lock
        }
        _ => Sm83Flow::Plain,
    }
}

/// True when `opcode` is a conditional call (`CALL cc,nn`) whose condition is
/// satisfied by flags register `f`, or an unconditional call (`CALL nn` / `RST n`).
#[must_use]
pub const fn call_will_be_taken(opcode: u8, f: u8) -> bool {
    match opcode {
        0xcd | 0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => true,
        0xc4 => (f & 0x80) == 0,
        0xcc => (f & 0x80) != 0,
        0xd4 => (f & 0x10) == 0,
        0xdc => (f & 0x10) != 0,
        _ => false,
    }
}

/// Decode one SM83 instruction from `bytes` starting at `pc`.
/// Returns `None` if `bytes` does not contain enough bytes for the instruction.
#[must_use]
pub fn decode_bytes(pc: u16, bytes: &[u8]) -> Option<DecodedSm83> {
    let &op = bytes.first()?;
    let len = usize::from(instruction_len(op));
    if bytes.len() < len {
        return None;
    }
    let slice = &bytes[..len];
    let next_pc = pc.wrapping_add(u16::try_from(len).ok()?);
    let flow = flow_of(op);
    let (mnemonic, text, target, documented) = match op {
        0x00..=0x3f => decode_low(op, pc, slice),
        0x76 => ("HALT", String::from("HALT"), None, true),
        0x40..=0x7f => {
            let dst = R8[usize::from((op >> 3) & 7)];
            let src = R8[usize::from(op & 7)];
            ("LD", format!("LD {dst}, {src}"), None, true)
        }
        0x80..=0xbf => decode_alu_reg(op),
        0xcb => decode_cb(slice[1]),
        0xc0..=0xff => decode_high(op, slice),
    };
    Some(DecodedSm83 {
        pc,
        next_pc,
        bytes: slice.to_vec(),
        mnemonic,
        text,
        target,
        flow,
        documented,
    })
}

fn decode_low(op: u8, pc: u16, bytes: &[u8]) -> (&'static str, String, Option<u16>, bool) {
    let pair = usize::from((op >> 4) & 3);
    let reg = R8[usize::from((op >> 3) & 7)];
    match op {
        0x00 => ("NOP", String::from("NOP"), None, true),
        0x08 => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("LD", format!("LD (${nn:04X}), SP"), None, true)
        }
        0x10 => {
            let text = if bytes[1] == 0 {
                String::from("STOP")
            } else {
                let pad = bytes[1];
                format!("STOP ${pad:02X}")
            };
            ("STOP", text, None, true)
        }
        0x18 => {
            let target = rel_target(pc, bytes[1]);
            ("JR", format!("JR ${target:04X}"), Some(target), true)
        }
        0x20 | 0x28 | 0x30 | 0x38 => {
            let cond = CC[usize::from((op >> 3) & 3)];
            let target = rel_target(pc, bytes[1]);
            (
                "JR",
                format!("JR {cond}, ${target:04X}"),
                Some(target),
                true,
            )
        }
        0x07 => ("RLCA", String::from("RLCA"), None, true),
        0x0f => ("RRCA", String::from("RRCA"), None, true),
        0x17 => ("RLA", String::from("RLA"), None, true),
        0x1f => ("RRA", String::from("RRA"), None, true),
        0x27 => ("DAA", String::from("DAA"), None, true),
        0x2f => ("CPL", String::from("CPL"), None, true),
        0x37 => ("SCF", String::from("SCF"), None, true),
        0x3f => ("CCF", String::from("CCF"), None, true),
        _ => decode_low_pattern(op, pair, reg, bytes),
    }
}

fn decode_low_pattern(
    op: u8,
    pair: usize,
    reg: &'static str,
    bytes: &[u8],
) -> (&'static str, String, Option<u16>, bool) {
    let rp = RP[pair];
    match op & 0x0f {
        0x01 => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("LD", format!("LD {rp}, ${nn:04X}"), None, true)
        }
        0x02 => {
            let dst = match pair {
                0 => "(BC)",
                1 => "(DE)",
                2 => "(HL+)",
                _ => "(HL-)",
            };
            ("LD", format!("LD {dst}, A"), None, true)
        }
        0x03 => ("INC", format!("INC {rp}"), None, true),
        0x04 | 0x0c => ("INC", format!("INC {reg}"), None, true),
        0x05 | 0x0d => ("DEC", format!("DEC {reg}"), None, true),
        0x06 | 0x0e => {
            let imm = bytes[1];
            ("LD", format!("LD {reg}, ${imm:02X}"), None, true)
        }
        0x09 => ("ADD", format!("ADD HL, {rp}"), None, true),
        0x0a => {
            let src = match pair {
                0 => "(BC)",
                1 => "(DE)",
                2 => "(HL+)",
                _ => "(HL-)",
            };
            ("LD", format!("LD A, {src}"), None, true)
        }
        0x0b => ("DEC", format!("DEC {rp}"), None, true),
        _ => unreachable!("handled in decode_low"),
    }
}

fn decode_alu_reg(op: u8) -> (&'static str, String, Option<u16>, bool) {
    let idx = usize::from((op >> 3) & 7);
    let mnemonic = ALU_NAMES[idx];
    let src = R8[usize::from(op & 7)];
    let text = match idx {
        0 | 1 | 3 => format!("{mnemonic} A, {src}"),
        _ => format!("{mnemonic} {src}"),
    };
    (mnemonic, text, None, true)
}

fn decode_high(op: u8, bytes: &[u8]) -> (&'static str, String, Option<u16>, bool) {
    let pair = usize::from((op >> 4) & 3);
    let cond = CC[usize::from((op >> 3) & 3)];
    match op {
        0xc0 | 0xc8 | 0xd0 | 0xd8 => ("RET", format!("RET {cond}"), None, true),
        0xc9 => ("RET", String::from("RET"), None, true),
        0xd9 => ("RETI", String::from("RETI"), None, true),
        0xc1 | 0xd1 | 0xe1 | 0xf1 => {
            let rp = RP_STK[pair];
            ("POP", format!("POP {rp}"), None, true)
        }
        0xc5 | 0xd5 | 0xe5 | 0xf5 => {
            let rp = RP_STK[pair];
            ("PUSH", format!("PUSH {rp}"), None, true)
        }
        0xc2 | 0xca | 0xd2 | 0xda => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("JP", format!("JP {cond}, ${nn:04X}"), Some(nn), true)
        }
        0xc3 => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("JP", format!("JP ${nn:04X}"), Some(nn), true)
        }
        0xe9 => ("JP", String::from("JP HL"), None, true),
        0xc4 | 0xcc | 0xd4 | 0xdc => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("CALL", format!("CALL {cond}, ${nn:04X}"), Some(nn), true)
        }
        0xcd => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("CALL", format!("CALL ${nn:04X}"), Some(nn), true)
        }
        0xc6 | 0xce | 0xd6 | 0xde | 0xe6 | 0xee | 0xf6 | 0xfe => {
            let idx = usize::from((op >> 3) & 7);
            let mnemonic = ALU_NAMES[idx];
            let imm = bytes[1];
            let text = match idx {
                0 | 1 | 3 => format!("{mnemonic} A, ${imm:02X}"),
                _ => format!("{mnemonic} ${imm:02X}"),
            };
            (mnemonic, text, None, true)
        }
        0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => {
            let vec = u16::from(op & 0x38);
            ("RST", format!("RST ${vec:02X}"), Some(vec), true)
        }
        0xe0 => {
            let addr = 0xff00 | u16::from(bytes[1]);
            ("LDH", format!("LDH (${addr:04X}), A"), None, true)
        }
        0xf0 => {
            let addr = 0xff00 | u16::from(bytes[1]);
            ("LDH", format!("LDH A, (${addr:04X})"), None, true)
        }
        0xe2 => ("LD", String::from("LD ($FF00+C), A"), None, true),
        0xf2 => ("LD", String::from("LD A, ($FF00+C)"), None, true),
        0xea => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("LD", format!("LD (${nn:04X}), A"), None, true)
        }
        0xfa => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            ("LD", format!("LD A, (${nn:04X})"), None, true)
        }
        0xe8 => {
            let signed = format_signed_offset(bytes[1]);
            ("ADD", format!("ADD SP, {signed}"), None, true)
        }
        0xf8 => {
            let signed = format_signed_offset(bytes[1]);
            ("LD", format!("LD HL, SP{signed}"), None, true)
        }
        0xf9 => ("LD", String::from("LD SP, HL"), None, true),
        0xf3 => ("DI", String::from("DI"), None, true),
        0xfb => ("EI", String::from("EI"), None, true),
        _ => ("DB", format!("DB ${op:02X}"), None, false),
    }
}

fn decode_cb(cb: u8) -> (&'static str, String, Option<u16>, bool) {
    let reg = R8[usize::from(cb & 7)];
    let bit = (cb >> 3) & 7;
    match cb >> 6 {
        0 => {
            let mnemonic = CB_ROT[usize::from(bit)];
            (mnemonic, format!("{mnemonic} {reg}"), None, true)
        }
        1 => ("BIT", format!("BIT {bit}, {reg}"), None, true),
        2 => ("RES", format!("RES {bit}, {reg}"), None, true),
        _ => ("SET", format!("SET {bit}, {reg}"), None, true),
    }
}

const fn rel_target(pc: u16, raw: u8) -> u16 {
    let disp = i8::from_ne_bytes([raw]);
    #[allow(clippy::cast_lossless)]
    let offset = disp as i16;
    pc.wrapping_add(2).wrapping_add_signed(offset)
}

fn format_signed_offset(raw: u8) -> String {
    let disp = i8::from_ne_bytes([raw]);
    if disp < 0 {
        let mag = disp.unsigned_abs();
        format!("-${mag:02X}")
    } else {
        format!("+${raw:02X}")
    }
}

/// Disassemble one instruction at `pc` using the live active mapping of `system`.
#[must_use]
pub fn decode_at(system: &System<Gb>, pc: u16) -> Option<GbDisassembled> {
    let bytes = [
        system.gb_peek(pc),
        system.gb_peek(pc.wrapping_add(1)),
        system.gb_peek(pc.wrapping_add(2)),
    ];
    let decoded = decode_bytes(pc, &bytes)?;
    let address = system.gb_banked_address(pc);
    let formatted_address = format_banked_address(address);
    Some(GbDisassembled {
        address,
        formatted_address,
        pc: decoded.pc,
        next_pc: decoded.next_pc,
        bytes: decoded.bytes,
        mnemonic: decoded.mnemonic,
        text: decoded.text,
        target: decoded.target,
        flow: decoded.flow,
        documented: decoded.documented,
    })
}

/// Disassemble `rows` consecutive instructions starting at `start_pc` in the
/// live active memory mapping.
#[must_use]
pub fn disassemble_range(system: &System<Gb>, start_pc: u16, rows: usize) -> Vec<GbDisassembled> {
    let mut out = Vec::with_capacity(rows);
    let mut pc = start_pc;
    for _ in 0..rows {
        let Some(row) = decode_at(system, pc) else {
            break;
        };
        pc = row.next_pc;
        out.push(row);
    }
    out
}

/// Disassemble `rows` consecutive instructions directly from a specified
/// `(region, bank)` even when that bank is not currently mapped onto the bus.
#[must_use]
pub fn disassemble_in_bank(
    system: &System<Gb>,
    region: GbMemoryRegion,
    bank: u16,
    start_pc: u16,
    rows: usize,
) -> Vec<GbDisassembled> {
    let mut out = Vec::with_capacity(rows);
    let mut pc = start_pc;
    for _ in 0..rows {
        let Some(b0) = system.gb_peek_banked(region, bank, pc) else {
            break;
        };
        let len = usize::from(instruction_len(b0));
        let mut buf = [0u8; 3];
        buf[0] = b0;
        let mut complete = true;
        for (i, slot) in buf.iter_mut().enumerate().take(len).skip(1) {
            let offset = u16::try_from(i).unwrap_or(0);
            if let Some(byte) = system.gb_peek_banked(region, bank, pc.wrapping_add(offset)) {
                *slot = byte;
            } else {
                complete = false;
                break;
            }
        }
        if !complete {
            break;
        }
        let Some(decoded) = decode_bytes(pc, &buf[..len]) else {
            break;
        };
        let address = GbBankedAddress::new(region, bank, pc);
        let formatted_address = format_banked_address(address);
        pc = decoded.next_pc;
        out.push(GbDisassembled {
            address,
            formatted_address,
            pc: decoded.pc,
            next_pc: decoded.next_pc,
            bytes: decoded.bytes,
            mnemonic: decoded.mnemonic,
            text: decoded.text,
            target: decoded.target,
            flow: decoded.flow,
            documented: decoded.documented,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_256_base_and_256_cb_opcodes() {
        for op in 0u8..=u8::MAX {
            if op == 0xcb {
                continue;
            }
            let bytes = [op, 0x34, 0x12];
            let decoded = decode_bytes(0x0150, &bytes).expect("every base opcode decodes");
            assert_eq!(decoded.bytes.len(), usize::from(instruction_len(op)));
            assert!(!decoded.text.is_empty());
        }
        for cb in 0u8..=u8::MAX {
            let bytes = [0xcb, cb];
            let decoded = decode_bytes(0x4000, &bytes).expect("every CB opcode decodes");
            assert_eq!(decoded.bytes.len(), 2);
            assert!(decoded.documented);
            assert_eq!(decoded.flow, Sm83Flow::Plain);
        }
    }

    #[test]
    fn decodes_key_instructions_and_targets() {
        assert_eq!(
            decode_bytes(0x0100, &[0xc3, 0x50, 0x01]).unwrap().text,
            "JP $0150"
        );
        let jr = decode_bytes(0x0150, &[0x20, 0xfe]).unwrap();
        assert_eq!(jr.text, "JR NZ, $0150");
        assert_eq!(jr.target, Some(0x0150));
        assert_eq!(jr.flow, Sm83Flow::Branch);

        let call = decode_bytes(0x4000, &[0xcd, 0x10, 0x41]).unwrap();
        assert_eq!(call.text, "CALL $4110");
        assert_eq!(call.target, Some(0x4110));
        assert_eq!(call.flow, Sm83Flow::Call);

        let ldh = decode_bytes(0x0150, &[0xe0, 0x40]).unwrap();
        assert_eq!(ldh.text, "LDH ($FF40), A");

        let bit = decode_bytes(0x0150, &[0xcb, 0x7e]).unwrap();
        assert_eq!(bit.text, "BIT 7, (HL)");

        let illegal = decode_bytes(0x0150, &[0xd3]).unwrap();
        assert!(!illegal.documented);
        assert_eq!(illegal.flow, Sm83Flow::Lock);
        assert_eq!(illegal.text, "DB $D3");
    }

    #[test]
    fn parses_banked_and_flat_addresses() {
        assert_eq!(parse_banked_address("02:4000"), Some((Some(0x02), 0x4000)));
        assert_eq!(
            parse_banked_address("$0A:$7FFF"),
            Some((Some(0x0a), 0x7fff))
        );
        assert_eq!(
            parse_banked_address("0x1FF:0x4010"),
            Some((Some(0x1ff), 0x4010))
        );
        assert_eq!(parse_banked_address("$0150"), Some((None, 0x0150)));
        assert_eq!(parse_banked_address("FF44"), Some((None, 0xff44)));
        assert_eq!(parse_banked_address("xyz"), None);
    }
}

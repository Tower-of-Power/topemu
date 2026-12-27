// SPDX-License-Identifier: MPL-2.0
//! Motorola mnemonics and operand widths for the two cartridge processors.
//! See `crates/top-m6801/src/lib.rs:64-75` (official, tables 8–14) and
//! `crates/top-m6801/src/cpu.rs:210-243` for the implemented encodings.
//! A blank cell denotes data. The two address-line tests are shown as TEST.

use alloc::{format, string::String};

use top_core::tvboy::Board;
use top_host_api::ListingLine;

const INHERENT: [&str; 32] = [
    "", "NOP", "", "", "LSRD", "ASLD", "TAP", "TPA", "INX", "DEX", "CLV", "SEV", "CLC", "SEC",
    "CLI", "SEI", "SBA", "CBA", "", "", "", "", "TAB", "TBA", "", "DAA", "", "ABA", "", "", "", "",
];
const BRANCH: [&str; 16] = [
    "BRA", "BRN", "BHI", "BLS", "BCC", "BCS", "BNE", "BEQ", "BVC", "BVS", "BPL", "BMI", "BGE",
    "BLT", "BGT", "BLE",
];
const STACK: [&str; 16] = [
    "TSX", "INS", "PULA", "PULB", "DES", "TXS", "PSHA", "PSHB", "PULX", "RTS", "ABX", "RTI",
    "PSHX", "MUL", "WAI", "SWI",
];
const UNARY: [&str; 16] = [
    "NEG", "", "", "COM", "LSR", "", "ROR", "ASR", "ASL", "ROL", "DEC", "", "INC", "TST", "JMP",
    "CLR",
];
const GROUP_A: [&str; 16] = [
    "SUBA", "CMPA", "SBCA", "SUBD", "ANDA", "BITA", "LDAA", "STAA", "EORA", "ADCA", "ORAA", "ADDA",
    "CPX", "JSR", "LDS", "STS",
];
const GROUP_B: [&str; 16] = [
    "SUBB", "CMPB", "SBCB", "ADDD", "ANDB", "BITB", "LDAB", "STAB", "EORB", "ADCB", "ORAB", "ADDB",
    "LDD", "STD", "LDX", "STX",
];

pub(super) fn decode(pc: u16, bytes: &[u8]) -> Option<(String, usize)> {
    let op = *bytes.first()?;
    let index = usize::from(op & 15);
    let name = match op {
        0x00..=0x1f => INHERENT[usize::from(op)],
        0x20..=0x2f => BRANCH[index],
        0x30..=0x3f => STACK[index],
        0x4e | 0x5e => "TEST",
        0x40..=0x7f => UNARY[index],
        0x8d => "BSR",
        0x87 | 0x8f | 0xc7 | 0xcd | 0xcf => return None,
        0x80..=0xbf => GROUP_A[index],
        _ => GROUP_B[index],
    };
    if name.is_empty() {
        return None;
    }
    let byte = || bytes.get(1).copied();
    let word = || Some(u16::from_be_bytes([byte()?, *bytes.get(2)?]));
    Some(match op {
        0x20..=0x2f | 0x8d => {
            let delta = i8::from_ne_bytes([byte()?]);
            let target = pc.wrapping_add(2).wrapping_add_signed(i16::from(delta));
            (format!("{name} ${target:04X}"), 2)
        }
        0x00..=0x1f | 0x30..=0x3f | 0x4e | 0x5e => (name.into(), 1),
        0x40..=0x4f => (format!("{name}A"), 1),
        0x50..=0x5f => (format!("{name}B"), 1),
        0x83 | 0x8c | 0x8e | 0xc3 | 0xcc | 0xce => (format!("{name} #${:04X}", word()?), 3),
        0x80..=0x8f | 0xc0..=0xcf => (format!("{name} #${:02X}", byte()?), 2),
        0x90..=0x9f | 0xd0..=0xdf => (format!("{name} ${:02X}", byte()?), 2),
        0x60..=0x6f | 0xa0..=0xaf | 0xe0..=0xef => (format!("{name} ${:02X},X", byte()?), 2),
        _ => (format!("{name} ${:04X}", word()?), 3),
    })
}

pub(super) fn row(board: &Board, pc: u16) -> ListingLine {
    // Operand fetches wrap on the CPU's 16-bit bus, even for an opcode at FFFF.
    let bytes = [0, 1, 2].map(|offset| board.peek(pc.wrapping_add(offset)));
    let (text, len) = decode(pc, &bytes).unwrap_or_else(|| (format!(".byte ${:02X}", bytes[0]), 1));
    ListingLine {
        pc: u32::from(pc),
        bytes: bytes[..len].to_vec(),
        label: None,
        text,
        target: None,
    }
}

// SPDX-License-Identifier: MPL-2.0
//! V810 disassembly with side-effect-free, board-provided byte peeks.

use alloc::{format, string::String, vec::Vec};
use top_v810::{
    BRANCH_NAMES, Format, Instruction, Op, Path, PcFx, Profile, decode as decode_words,
    decode_as as decode_words_as, instruction_len,
};

/// One V810 listing row at a full CPU address.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decoded {
    pub pc: u32,
    pub next: u32,
    pub bytes: Vec<u8>,
    pub text: String,
    pub target: Option<u32>,
}

/// Decode one PC-FX instruction. Only addresses belonging to the selected form
/// are peeked, including the extension of a reserved FPP form.
#[must_use]
pub fn decode(pc: u32, peek: impl FnMut(u32) -> Option<u8>) -> Option<Decoded> {
    decode_as::<PcFx>(pc, peek)
}

/// As [`decode`], for the instruction set of one processor profile.
#[must_use]
pub fn decode_as<P: Profile>(pc: u32, mut peek: impl FnMut(u32) -> Option<u8>) -> Option<Decoded> {
    if pc & 1 != 0 {
        return None;
    }
    let first = u16::from_le_bytes([peek(pc)?, peek(pc.wrapping_add(1))?]);
    let len = instruction_len(first);
    let mut bytes = first.to_le_bytes().to_vec();
    let extension = if len == 4 {
        let tail = [peek(pc.wrapping_add(2))?, peek(pc.wrapping_add(3))?];
        bytes.extend_from_slice(&tail);
        u16::from_le_bytes(tail)
    } else {
        0
    };
    let instruction = decode_words_as::<P>(first, extension);
    let target = if instruction.op == Op::Bcond && instruction.condition() == 13 {
        None
    } else {
        instruction.branch_target(pc)
    };
    Some(Decoded {
        pc,
        next: pc.wrapping_add(u32::from(len)),
        bytes,
        text: text(instruction, target),
        target,
    })
}

/// Decode up to `rows` PC-FX instructions, stopping at an unavailable byte.
#[must_use]
pub fn listing(pc: u32, rows: usize, peek: impl FnMut(u32) -> Option<u8>) -> Vec<Decoded> {
    listing_as::<PcFx>(pc, rows, peek)
}

/// As [`listing`], for the instruction set of one processor profile.
#[must_use]
pub fn listing_as<P: Profile>(
    mut pc: u32,
    rows: usize,
    mut peek: impl FnMut(u32) -> Option<u8>,
) -> Vec<Decoded> {
    let mut listing = Vec::new();
    for _ in 0..rows {
        let Some(row) = decode_as::<P>(pc, &mut peek) else {
            break;
        };
        pc = row.next;
        listing.push(row);
    }
    listing
}

fn text(i: Instruction, target: Option<u32>) -> String {
    let (x, y, b) = (i.x(), i.y(), i.extension);
    let form = i.op.form();
    let name = form.mnemonic;
    match i.op {
        Op::IllegalShort => return format!(".hword {:#06x}", i.first),
        Op::IllegalLong => return format!(".hword {:#06x}, {b:#06x}", i.first),
        Op::Jmp => return format!("JMP [r{x}]"),
        Op::Reti | Op::Halt | Op::Cli | Op::Sei => return String::from(name),
        Op::Xb | Op::Xh => return format!("{name} r{y}"),
        Op::Trap => return format!("TRAP {x}"),
        Op::Ldsr => return format!("LDSR r{y}, {x}"),
        Op::Stsr => return format!("STSR {x}, r{y}"),
        Op::Setf => return format!("SETF {}, r{y}", x & 15),
        _ => {}
    }
    if matches!(form.path, Path::Search | Path::String) {
        return String::from(name);
    }
    match form.format {
        Format::I | Format::VII => format!("{name} r{x}, r{y}"),
        Format::II if matches!(i.op, Op::ShlImm | Op::ShrImm | Op::SarImm) => {
            format!("{name} {x}, r{y}")
        }
        Format::II => format!("{name} {}, r{y}", i.imm5()),
        Format::III => {
            let name = BRANCH_NAMES[usize::from(i.condition())];
            target.map_or_else(
                || String::from(name),
                |address| format!("{name} {address:#010x}"),
            )
        }
        Format::IV => format!("{name} {:#010x}", target.unwrap_or_default()),
        Format::V if matches!(i.op, Op::Movea | Op::Addi) => {
            format!("{name} {}, r{x}, r{y}", i.imm16())
        }
        Format::V => format!("{name} {b:#06x}, r{x}, r{y}"),
        Format::VI if matches!(form.path, Path::Store | Path::Output) => {
            format!("{name} r{y}, {}[r{x}]", i.imm16())
        }
        Format::VI => format!("{name} {}[r{x}], r{y}", i.imm16()),
    }
}

/// General register names used in the debugger.
pub const GPRS: [&str; 32] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15", "r16", "r17", "r18", "r19", "r20", "r21", "r22", "r23", "r24", "r25", "r26", "r27",
    "r28", "r29", "r30", "r31",
];

/// System register ID of PSW.
pub const PSW_REGISTER: u8 = 5;

/// Named V810 system registers in hardware ID order.
pub const SYSTEM_REGISTERS: [(u8, &str); 10] = [
    (0, "EIPC"),
    (1, "EIPSW"),
    (2, "FEPC"),
    (3, "FEPSW"),
    (4, "ECR"),
    (5, "PSW"),
    (6, "PIR"),
    (7, "TKCW"),
    (24, "CHCW"),
    (25, "ADTRE"),
];

/// Integer and floating-point flags in PSW. FPP instructions use the general
/// register file for the raw 32-bit operands and results.
pub const FLAGS: [(&str, u32); 10] = {
    use top_v810::psw::{CY, FIV, FOV, FPR, FRO, FUD, FZD, OV, S, Z};
    [
        ("Z", Z),
        ("S", S),
        ("OV", OV),
        ("CY", CY),
        ("FPR", FPR),
        ("FUD", FUD),
        ("FOV", FOV),
        ("FZD", FZD),
        ("FIV", FIV),
        ("FRO", FRO),
    ]
};

#[must_use]
pub fn general_register(name: &str) -> Option<u8> {
    let id = name.strip_prefix(['r', 'R'])?.parse::<u8>().ok()?;
    (id < 32).then_some(id)
}

#[must_use]
pub fn system_register(name: &str) -> Option<u8> {
    SYSTEM_REGISTERS
        .iter()
        .find_map(|&(id, reg)| reg.eq_ignore_ascii_case(name).then_some(id))
}

/// Decode bytes captured in a trace or already available to a debugger.
#[must_use]
pub fn decode_bytes(pc: u32, bytes: &[u8]) -> Option<Decoded> {
    decode(pc, |address| {
        bytes.get(address.wrapping_sub(pc) as usize).copied()
    })
}

/// V810 transfers that affect debugger navigation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlFlow {
    Call { len: u8 },
    LinkReturn,
    ExceptionReturn,
    Other,
}

/// Classify the actual words retired by the CPU.
#[must_use]
pub const fn control_flow(first: u16, extension: Option<u16>) -> ControlFlow {
    let second = match extension {
        Some(word) => word,
        None => 0,
    };
    let decoded = decode_words(first, second);
    match decoded.op {
        Op::Jal => ControlFlow::Call {
            len: decoded.byte_len(),
        },
        Op::Jmp if decoded.x() == 31 => ControlFlow::LinkReturn,
        Op::Reti => ControlFlow::ExceptionReturn,
        _ => ControlFlow::Other,
    }
}

/// A normal or duplexed exception frame is active.
#[must_use]
pub const fn exception_active(psw: u32) -> bool {
    psw & (top_v810::psw::EP | top_v810::psw::NP) != 0
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{decode, decode_bytes, listing, listing_as};
    use top_v810::Nvc;

    /// The six forms that only the Virtual Boy's processor has are reserved
    /// words for the PC-FX.
    #[test]
    fn a_profile_selects_its_own_instructions() {
        let words: [u16; 11] = [
            0x5800, 0x7800, 0xf8e0, 0x2000, 0xf8e0, 0x2400, 0xf906, 0x2800, 0xf906, 0x3000, 0x0043,
        ];
        let bytes: Vec<u8> = words.into_iter().flat_map(u16::to_le_bytes).collect();
        let peek = |address| bytes.get(address as usize).copied();
        let text = |rows: Vec<super::Decoded>| rows.into_iter().map(|row| row.text);
        let nvc = listing_as::<Nvc>(0, 9, peek);
        let pc_fx = listing(0, 9, peek);
        for rows in [&nvc, &pc_fx] {
            let read: Vec<u8> = rows.iter().flat_map(|row| row.bytes.clone()).collect();
            assert_eq!(read, bytes);
        }
        assert!(text(nvc).eq([
            "CLI",
            "SEI",
            "XB r7",
            "XH r7",
            "REV r6, r8",
            "MPYHW r6, r8",
            "MOV r3, r2",
        ]));
        assert!(text(pc_fx).eq([
            ".hword 0x5800",
            ".hword 0x7800",
            ".hword 0xf8e0, 0x2000",
            ".hword 0xf8e0, 0x2400",
            ".hword 0xf906, 0x2800",
            ".hword 0xf906, 0x3000",
            "MOV r3, r2",
        ]));
    }

    #[test]
    fn listing_uses_shared_lengths_and_wraps_addresses() {
        let bytes = [0x00, 0xc8, 0x00, 0xf8, 0xff, 0xff, 0x03, 0x8a];
        let rows = listing(0xffff_fffc, 5, |address| {
            bytes.get(address.wrapping_add(4) as usize).copied()
        });
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].text, ".hword 0xc800");
        assert_eq!(rows[1].text, ".hword 0xf800, 0xffff");
        assert_eq!(rows[1].next, 2);
        assert_eq!(rows[2].text, "BR 0x00000004");
        assert_eq!(rows[2].target, Some(4));
        assert!(decode(1, |_| Some(0)).is_none());
    }

    #[test]
    fn captured_listing_refuses_a_truncated_extension() {
        let bytes = [0x00, 0xac, 0x08, 0x00];
        assert!(decode_bytes(0xffff_fffe, &bytes[..3]).is_none());
        let row = decode_bytes(0xffff_fffe, &bytes).unwrap();
        assert_eq!(row.next, 2);
        assert_eq!(row.target, Some(6));
        assert_eq!(row.bytes, bytes);
    }
}

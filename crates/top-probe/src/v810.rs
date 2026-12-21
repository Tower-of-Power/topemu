// SPDX-License-Identifier: MPL-2.0
//! V810 disassembly with side-effect-free, board-provided byte peeks.

use alloc::{format, string::String, vec::Vec};
use top_v810::{
    BRANCH_NAMES, Format, Instruction, Op, Path, decode as decode_words, instruction_len,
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

/// Decode one instruction. Only addresses belonging to the selected form
/// are peeked, including the extension of a reserved FPP form.
#[must_use]
pub fn decode(pc: u32, mut peek: impl FnMut(u32) -> Option<u8>) -> Option<Decoded> {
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
    let instruction = decode_words(first, extension);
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

/// Decode up to `rows` instructions, stopping at an unavailable byte.
#[must_use]
pub fn listing(mut pc: u32, rows: usize, mut peek: impl FnMut(u32) -> Option<u8>) -> Vec<Decoded> {
    let mut listing = Vec::new();
    for _ in 0..rows {
        let Some(row) = decode(pc, &mut peek) else {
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
        Op::Reti | Op::Halt => return String::from(name),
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

#[cfg(test)]
mod tests {
    use super::{decode, listing};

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
}

// SPDX-License-Identifier: MPL-2.0
//! `HuC6280` instruction listing with logical addresses and physical MPR banks.

use alloc::{format, string::String};
use top_core::pce::cpu_translate;
pub use top_core::pce::{CpuMode as Mode, CpuOpcode as Opcode, cpu_opcode as opcode};

pub use crate::mos6502::Flow;

/// One decoded instruction and the translation of its opcode byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    pub pc: u16,
    /// Logical 8 KiB page index into the MPR array.
    pub page: u8,
    /// Physical bank selected by that MPR.
    pub bank: u8,
    pub physical: u32,
    pub bytes: &'a [u8],
    pub opcode: Opcode,
    pub text: String,
    /// Static logical branch, call or jump destination.
    pub target: Option<u16>,
    pub flow: Flow,
}

/// Decode an instruction from bytes read in logical address order. The
/// caller translates each operand byte independently when crossing a page.
#[must_use]
pub fn decode<'a>(pc: u16, bytes: &'a [u8], mpr: &[u8; 8]) -> Option<Row<'a>> {
    let first = *bytes.first()?;
    let op = opcode(first);
    let slice = bytes.get(..usize::from(op.bytes))?;
    let (operand, target) = operands(op.mode, pc, slice)?;
    let flow = match op.mnemonic {
        "BRK" => Flow::Break,
        "BSR" | "JSR" => Flow::Call,
        "JMP" => Flow::Jump,
        "RTI" | "RTS" => Flow::Return,
        _ if matches!(op.mode, Mode::Rel | Mode::Zr) => Flow::Branch,
        _ => Flow::Plain,
    };
    let target = match (flow, op.mode) {
        (Flow::Call | Flow::Jump, Mode::Abs) => Some(word(slice, 1)?),
        _ => target,
    };
    let text = if let Some(operand) = operand {
        format!("{} {operand}", op.mnemonic)
    } else {
        String::from(op.mnemonic)
    };
    let page = pc.to_be_bytes()[0] >> 5;
    Some(Row {
        pc,
        page,
        bank: mpr[usize::from(page)],
        physical: cpu_translate(mpr, pc),
        bytes: slice,
        opcode: op,
        text,
        target,
        flow,
    })
}

fn word(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes([
        *bytes.get(offset)?,
        *bytes.get(offset + 1)?,
    ]))
}

fn relative(pc: u16, len: u16, offset: u8) -> u16 {
    pc.wrapping_add(len)
        .wrapping_add_signed(i16::from(i8::from_ne_bytes([offset])))
}

fn operands(mode: Mode, pc: u16, bytes: &[u8]) -> Option<(Option<String>, Option<u16>)> {
    use Mode::{
        Abs, Acc, Ai, Ax, Axi, Ay, Blk, Ia, Iax, Imm, Imp, Ix, Iy, Iz, Izx, Pad, Rel, Zi, Zp, Zr,
        Zx, Zy,
    };
    if matches!(mode, Imp | Pad) {
        return Some((None, None));
    }
    if mode == Acc {
        return Some((Some(String::from("A")), None));
    }
    let byte = *bytes.get(1)?;
    let operand = match mode {
        Imm => format!("#${byte:02X}"),
        Zp => format!("${byte:02X}"),
        Zx => format!("${byte:02X},X"),
        Zy => format!("${byte:02X},Y"),
        Zi => format!("(${byte:02X})"),
        Ix => format!("(${byte:02X},X)"),
        Iy => format!("(${byte:02X}),Y"),
        Abs => format!("${:04X}", word(bytes, 1)?),
        Ax => format!("${:04X},X", word(bytes, 1)?),
        Ay => format!("${:04X},Y", word(bytes, 1)?),
        Ai => format!("(${:04X})", word(bytes, 1)?),
        Axi => format!("(${:04X},X)", word(bytes, 1)?),
        Iz => format!("#${byte:02X},${:02X}", bytes.get(2)?),
        Izx => format!("#${byte:02X},${:02X},X", bytes.get(2)?),
        Ia => format!("#${byte:02X},${:04X}", word(bytes, 2)?),
        Iax => format!("#${byte:02X},${:04X},X", word(bytes, 2)?),
        Blk => format!(
            "${:04X},${:04X},${:04X}",
            word(bytes, 1)?,
            word(bytes, 3)?,
            word(bytes, 5)?
        ),
        Rel => {
            let target = relative(pc, 2, byte);
            return Some((Some(format!("${target:04X}")), Some(target)));
        }
        Zr => {
            let target = relative(pc, 3, *bytes.get(2)?);
            return Some((Some(format!("${byte:02X},${target:04X}")), Some(target)));
        }
        Imp | Acc | Pad => return None,
    };
    Some((Some(operand), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_operands_and_mapper_bank() {
        let map = [0xff, 0xf8, 0x45, 0, 0, 0, 0, 0];
        let bytes = [0xe3, 0x80, 0x22, 0x02, 0x04, 0x04, 0x00];
        let row = decode(0x5fff, &bytes, &map).unwrap();
        assert_eq!((row.page, row.bank, row.physical), (2, 0x45, 0x8_bfff));
        assert_eq!(row.text, "TIA $2280,$0402,$0004");
        assert_eq!(decode(0x5fff, &bytes[..6], &map), None);
    }

    #[test]
    fn wraparound_control_flow_and_special_widths() {
        let map = [0; 8];
        let row = decode(0xfffe, &[0x44, 0x80], &map).unwrap();
        assert_eq!(row.flow, Flow::Call);
        assert_eq!(row.target, Some(0xff80));
        assert_eq!(
            decode(0, &[0xb3, 0x81, 0x45, 0x23], &map).unwrap().text,
            "TST #$81,$2345,X"
        );
        assert_eq!(decode(0, &[0x00], &map), None);
        assert!(!decode(0, &[0x5c], &map).unwrap().opcode.documented);
    }
}

/// Format a physical row. Relative destinations can be named within the
/// supplied bank; crossing its edge depends on the logical successor MPR.
#[must_use]
pub fn physical_text(row: &Row<'_>, address: top_core::pce::PceBankAddress) -> String {
    if !matches!(row.opcode.mode, Mode::Rel | Mode::Zr) {
        return row.text.clone();
    }
    let displacement = i8::from_ne_bytes([row.bytes[row.bytes.len() - 1]]);
    let offset =
        i32::from(address.offset()) + i32::from(row.opcode.bytes) + i32::from(displacement);
    let target = u16::try_from(offset)
        .ok()
        .and_then(|offset| top_core::pce::PceBankAddress::new(address.bank(), offset))
        .map_or_else(
            || format!("{displacement:+}"),
            |target| format!("${target}"),
        );
    if row.opcode.mode == Mode::Zr {
        format!("{} ${:02X},{target}", row.opcode.mnemonic, row.bytes[1])
    } else {
        format!("{} {target}", row.opcode.mnemonic)
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Decode a snapshot of 6502-family instruction bytes, without touching a live bus.
//!
//! The decoder serves the Atari 2600's 6507 listing and works for any NMOS 6502
//! board. It follows the opcode index of `top-6502` (§3 of its module header),
//! which names every undocumented encoding the cores execute. Mnemonics are
//! the ones of that index: the combined read-modify-write family is `SLO`, `RLA`,
//! `SRE`, `RRA`, `DCP` and `ISC`, and the stores through the AND-ed high byte are
//! `SHA`, `SHX`, `SHY` and `TAS`.
//!
//! - The text is the mnemonic, then the operand in the usual assembler notation:
//!   `LDA #$12`, `LDA $12,X`, `LDA ($12),Y`, `JMP ($1234)`, `ASL A`. A relative
//!   branch shows its target address, wrapped at 16 bits like the program counter.
//! - Every opcode has an encoding, so a listing never meets a byte that is no
//!   instruction. The twelve `JAM` encodings (`$x2`) decode as one byte, because
//!   the CPU never retires one.
//! - `BRK` is two bytes long: the opcode and the padding byte after it.
//! - The decoder reports the control-flow class, so that a debugger can tell calls,
//!   returns and jumps without matching on text.

use alloc::{format, string::String};

/// How an instruction takes its operand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Implied,
    Accumulator,
    Immediate,
    Relative,
    ZeroPage,
    ZeroPageX,
    ZeroPageY,
    Absolute,
    AbsoluteX,
    AbsoluteY,
    /// `(zp,X)`
    IndexedIndirect,
    /// `(zp),Y`
    IndirectIndexed,
    /// `(abs)`, JMP only.
    Indirect,
}

impl Mode {
    /// Instruction length in bytes, opcode included. `BRK` adds its padding byte
    /// in [`instruction_len`].
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Implied | Self::Accumulator => 1,
            Self::Immediate
            | Self::Relative
            | Self::ZeroPage
            | Self::ZeroPageX
            | Self::ZeroPageY
            | Self::IndexedIndirect
            | Self::IndirectIndexed => 2,
            Self::Absolute | Self::AbsoluteX | Self::AbsoluteY | Self::Indirect => 3,
        }
    }
}

/// What an instruction does to the flow of control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flow {
    /// Falls through.
    Plain,
    /// `JSR`: pushes a return address.
    Call,
    /// `RTS` or `RTI`.
    Return,
    /// `JMP`.
    Jump,
    /// A conditional relative branch.
    Branch,
    /// `BRK`: pushes a frame and takes the IRQ vector.
    Break,
    /// `JAM`: the CPU halts.
    Jam,
}

/// One decoded instruction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row<'a> {
    /// The address of the opcode.
    pub pc: u16,
    /// The bytes of this instruction, opcode first.
    pub bytes: &'a [u8],
    pub mnemonic: &'static str,
    pub mode: Mode,
    /// Mnemonic and operand.
    pub text: String,
    /// The static target of a branch, `JSR` or absolute `JMP`.
    pub target: Option<u16>,
    pub flow: Flow,
    /// False for an encoding the original NMOS data sheet does not list.
    pub documented: bool,
}

impl Row<'_> {
    /// Format the instruction with a leading asterisk on undocumented encodings.
    #[must_use]
    pub fn marked_text(&self) -> String {
        if self.documented {
            self.text.clone()
        } else {
            format!("*{}", self.text)
        }
    }
}

/// The opcode index, row by row (`top-6502` §3). The suffix after the three-letter
/// mnemonic selects the mode: none implied, `A` accumulator, `#` immediate,
/// `r` relative, `z`/`zx`/`zy` zero page, `a`/`ax`/`ay` absolute, `i` `(zp,X)`,
/// `j` `(zp),Y` and `p` `(abs)`.
const INDEX: [&str; 256] = [
    // 0x00
    "BRK", "ORAi", "JAM", "SLOi", "NOPz", "ORAz", "ASLz", "SLOz", "PHP", "ORA#", "ASLA", "ANC#",
    "NOPa", "ORAa", "ASLa", "SLOa", // 0x10
    "BPLr", "ORAj", "JAM", "SLOj", "NOPzx", "ORAzx", "ASLzx", "SLOzx", "CLC", "ORAay", "NOP",
    "SLOay", "NOPax", "ORAax", "ASLax", "SLOax", // 0x20
    "JSRa", "ANDi", "JAM", "RLAi", "BITz", "ANDz", "ROLz", "RLAz", "PLP", "AND#", "ROLA", "ANC#",
    "BITa", "ANDa", "ROLa", "RLAa", // 0x30
    "BMIr", "ANDj", "JAM", "RLAj", "NOPzx", "ANDzx", "ROLzx", "RLAzx", "SEC", "ANDay", "NOP",
    "RLAay", "NOPax", "ANDax", "ROLax", "RLAax", // 0x40
    "RTI", "EORi", "JAM", "SREi", "NOPz", "EORz", "LSRz", "SREz", "PHA", "EOR#", "LSRA", "ALR#",
    "JMPa", "EORa", "LSRa", "SREa", // 0x50
    "BVCr", "EORj", "JAM", "SREj", "NOPzx", "EORzx", "LSRzx", "SREzx", "CLI", "EORay", "NOP",
    "SREay", "NOPax", "EORax", "LSRax", "SREax", // 0x60
    "RTS", "ADCi", "JAM", "RRAi", "NOPz", "ADCz", "RORz", "RRAz", "PLA", "ADC#", "RORA", "ARR#",
    "JMPp", "ADCa", "RORa", "RRAa", // 0x70
    "BVSr", "ADCj", "JAM", "RRAj", "NOPzx", "ADCzx", "RORzx", "RRAzx", "SEI", "ADCay", "NOP",
    "RRAay", "NOPax", "ADCax", "RORax", "RRAax", // 0x80
    "NOP#", "STAi", "NOP#", "SAXi", "STYz", "STAz", "STXz", "SAXz", "DEY", "NOP#", "TXA", "ANE#",
    "STYa", "STAa", "STXa", "SAXa", // 0x90
    "BCCr", "STAj", "JAM", "SHAj", "STYzx", "STAzx", "STXzy", "SAXzy", "TYA", "STAay", "TXS",
    "TASay", "SHYax", "STAax", "SHXay", "SHAay", // 0xA0
    "LDY#", "LDAi", "LDX#", "LAXi", "LDYz", "LDAz", "LDXz", "LAXz", "TAY", "LDA#", "TAX", "LXA#",
    "LDYa", "LDAa", "LDXa", "LAXa", // 0xB0
    "BCSr", "LDAj", "JAM", "LAXj", "LDYzx", "LDAzx", "LDXzy", "LAXzy", "CLV", "LDAay", "TSX",
    "LASay", "LDYax", "LDAax", "LDXay", "LAXay", // 0xC0
    "CPY#", "CMPi", "NOP#", "DCPi", "CPYz", "CMPz", "DECz", "DCPz", "INY", "CMP#", "DEX", "AXS#",
    "CPYa", "CMPa", "DECa", "DCPa", // 0xD0
    "BNEr", "CMPj", "JAM", "DCPj", "NOPzx", "CMPzx", "DECzx", "DCPzx", "CLD", "CMPay", "NOP",
    "DCPay", "NOPax", "CMPax", "DECax", "DCPax", // 0xE0
    "CPX#", "SBCi", "NOP#", "ISCi", "CPXz", "SBCz", "INCz", "ISCz", "INX", "SBC#", "NOP", "SBC#",
    "CPXa", "SBCa", "INCa", "ISCa", // 0xF0
    "BEQr", "SBCj", "JAM", "ISCj", "NOPzx", "SBCzx", "INCzx", "ISCzx", "SED", "SBCay", "NOP",
    "ISCay", "NOPax", "SBCax", "INCax", "ISCax",
];

/// The encodings of the original NMOS data sheet: every opcode that is not in
/// one of the undocumented families below, minus the NOP and `SBC` aliases.
fn documented(byte: u8, mnemonic: &str) -> bool {
    match mnemonic {
        // The combined and unstable families have no documented encoding.
        "SLO" | "RLA" | "SRE" | "RRA" | "DCP" | "ISC" | "SAX" | "LAX" | "ANC" | "ALR" | "ARR"
        | "ANE" | "LXA" | "AXS" | "SHA" | "SHX" | "SHY" | "TAS" | "LAS" | "JAM" => false,
        // Only $EA is the documented NOP, and only $E9 the documented SBC.
        "NOP" => byte == 0xea,
        "SBC" => byte != 0xeb,
        _ => true,
    }
}

/// Whether `byte` is one of the 151 documented NMOS 6502 encodings shared verbatim
/// with the CMOS 65SC02 instruction set.
#[must_use]
pub(crate) fn is_documented(byte: u8) -> bool {
    let (mnemonic, _) = opcode(byte);
    documented(byte, mnemonic)
}

const fn mode_of(suffix: &str) -> Mode {
    // `str` equality is not const, so compare the bytes.
    match suffix.as_bytes() {
        b"" => Mode::Implied,
        b"A" => Mode::Accumulator,
        b"#" => Mode::Immediate,
        b"r" => Mode::Relative,
        b"z" => Mode::ZeroPage,
        b"zx" => Mode::ZeroPageX,
        b"zy" => Mode::ZeroPageY,
        b"a" => Mode::Absolute,
        b"ax" => Mode::AbsoluteX,
        b"ay" => Mode::AbsoluteY,
        b"i" => Mode::IndexedIndirect,
        b"j" => Mode::IndirectIndexed,
        b"p" => Mode::Indirect,
        _ => panic!("unknown mode suffix in the opcode index"),
    }
}

/// The mnemonic and addressing mode of an opcode.
#[must_use]
pub fn opcode(opcode: u8) -> (&'static str, Mode) {
    let entry = INDEX[usize::from(opcode)];
    let (mnemonic, suffix) = entry.split_at(3.min(entry.len()));
    (mnemonic, mode_of(suffix))
}

/// The length in bytes of the instruction that starts with `opcode`.
/// `BRK` counts its padding byte.
#[must_use]
pub fn instruction_len(opcode_byte: u8) -> usize {
    if opcode_byte == 0 {
        return 2;
    }
    opcode(opcode_byte).1.bytes()
}

fn flow_of(mnemonic: &str, mode: Mode) -> Flow {
    match mnemonic {
        "JSR" => Flow::Call,
        "RTS" | "RTI" => Flow::Return,
        "JMP" => Flow::Jump,
        "BRK" => Flow::Break,
        "JAM" => Flow::Jam,
        _ if mode == Mode::Relative => Flow::Branch,
        _ => Flow::Plain,
    }
}

/// The control-flow class of an opcode byte.
#[must_use]
pub fn flow(opcode_byte: u8) -> Flow {
    let (mnemonic, mode) = opcode(opcode_byte);
    flow_of(mnemonic, mode)
}

/// Decode the first complete instruction at `pc`. Returns `None` if more bytes
/// are needed. The program counter and the targets wrap at 16 bits.
#[must_use]
pub fn decode(pc: u16, bytes: &[u8]) -> Option<Row<'_>> {
    let first = *bytes.first()?;
    let (mnemonic, mode) = opcode(first);
    let len = instruction_len(first);
    let bytes = bytes.get(..len)?;
    let byte = |index: usize| bytes[index];
    let word = || u16::from_le_bytes([bytes[1], bytes[2]]);
    let mut target = None;
    let operand = match mode {
        Mode::Implied => String::new(),
        Mode::Accumulator => "A".into(),
        Mode::Immediate => format!("#${:02X}", byte(1)),
        Mode::Relative => {
            let to = pc
                .wrapping_add(2)
                .wrapping_add_signed(i16::from(i8::from_ne_bytes([byte(1)])));
            target = Some(to);
            format!("${to:04X}")
        }
        Mode::ZeroPage => format!("${:02X}", byte(1)),
        Mode::ZeroPageX => format!("${:02X},X", byte(1)),
        Mode::ZeroPageY => format!("${:02X},Y", byte(1)),
        Mode::Absolute => {
            if matches!(mnemonic, "JMP" | "JSR") {
                target = Some(word());
            }
            format!("${:04X}", word())
        }
        Mode::AbsoluteX => format!("${:04X},X", word()),
        Mode::AbsoluteY => format!("${:04X},Y", word()),
        Mode::IndexedIndirect => format!("(${:02X},X)", byte(1)),
        Mode::IndirectIndexed => format!("(${:02X}),Y", byte(1)),
        Mode::Indirect => format!("(${:04X})", word()),
    };
    let text = if operand.is_empty() {
        mnemonic.into()
    } else {
        format!("{mnemonic} {operand}")
    };
    Some(Row {
        pc,
        bytes,
        mnemonic,
        mode,
        text,
        target,
        flow: flow_of(mnemonic, mode),
        documented: documented(first, mnemonic),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(pc: u16, bytes: &[u8]) -> String {
        decode(pc, bytes).expect("complete instruction").text
    }

    #[test]
    fn documented_forms_use_the_usual_notation() {
        assert_eq!(text(0xf000, &[0xa9, 0x12]), "LDA #$12");
        assert_eq!(text(0xf000, &[0xb5, 0x80]), "LDA $80,X");
        assert_eq!(text(0xf000, &[0xb6, 0x80]), "LDX $80,Y");
        assert_eq!(text(0xf000, &[0xad, 0x34, 0x12]), "LDA $1234");
        assert_eq!(text(0xf000, &[0xbd, 0x34, 0x12]), "LDA $1234,X");
        assert_eq!(text(0xf000, &[0xb9, 0x34, 0x12]), "LDA $1234,Y");
        assert_eq!(text(0xf000, &[0xa1, 0x20]), "LDA ($20,X)");
        assert_eq!(text(0xf000, &[0xb1, 0x20]), "LDA ($20),Y");
        assert_eq!(text(0xf000, &[0x6c, 0xfc, 0xff]), "JMP ($FFFC)");
        assert_eq!(text(0xf000, &[0x0a]), "ASL A");
        assert_eq!(text(0xf000, &[0x85, 0x02]), "STA $02");
        assert_eq!(text(0xf000, &[0xea]), "NOP");
    }

    #[test]
    fn branches_show_wrapped_targets() {
        let forward = decode(0xf000, &[0xd0, 0x05]).unwrap();
        assert_eq!(forward.text, "BNE $F007");
        assert_eq!(forward.target, Some(0xf007));
        assert_eq!(forward.flow, Flow::Branch);
        let back = decode(0xf010, &[0xf0, 0xfe]).unwrap();
        assert_eq!(back.target, Some(0xf010));
        let wrap = decode(0xfffe, &[0x10, 0x04]).unwrap();
        assert_eq!(wrap.target, Some(0x0004));
    }

    #[test]
    fn calls_returns_and_jumps_are_classified() {
        let call = decode(0xf000, &[0x20, 0x00, 0xf1]).unwrap();
        assert_eq!((call.flow, call.target), (Flow::Call, Some(0xf100)));
        let jump = decode(0xf000, &[0x4c, 0x00, 0xf2]).unwrap();
        assert_eq!((jump.flow, jump.target), (Flow::Jump, Some(0xf200)));
        assert_eq!(decode(0xf000, &[0x6c, 0, 0]).unwrap().target, None);
        assert_eq!(flow(0x60), Flow::Return);
        assert_eq!(flow(0x40), Flow::Return);
        assert_eq!(flow(0xea), Flow::Plain);
        assert_eq!(flow(0x02), Flow::Jam);
        assert_eq!(flow(0x00), Flow::Break);
    }

    #[test]
    fn brk_consumes_its_padding_byte() {
        let row = decode(0xf000, &[0x00, 0xff, 0xea]).unwrap();
        assert_eq!((row.text.as_str(), row.bytes), ("BRK", &[0x00, 0xff][..]));
        assert_eq!(decode(0xf000, &[0x00]), None);
    }

    #[test]
    fn undocumented_encodings_keep_the_index_names() {
        assert_eq!(text(0, &[0xa7, 0x80]), "LAX $80");
        assert_eq!(text(0, &[0x87, 0x80]), "SAX $80");
        assert_eq!(text(0, &[0xc7, 0x80]), "DCP $80");
        assert_eq!(text(0, &[0xe7, 0x80]), "ISC $80");
        assert_eq!(text(0, &[0x07, 0x80]), "SLO $80");
        assert_eq!(text(0, &[0x1f, 0x00, 0x10]), "SLO $1000,X");
        assert_eq!(text(0, &[0x0b, 0x10]), "ANC #$10");
        assert_eq!(text(0, &[0xcb, 0x10]), "AXS #$10");
        assert_eq!(text(0, &[0x9e, 0x00, 0x10]), "SHX $1000,Y");
        assert_eq!(text(0, &[0xbb, 0x00, 0x10]), "LAS $1000,Y");
        assert_eq!(text(0, &[0x04, 0x44]), "NOP $44");
        assert_eq!(text(0, &[0x1c, 0x00, 0x10]), "NOP $1000,X");
        assert_eq!(text(0, &[0x80, 0x01]), "NOP #$01");
        assert_eq!(text(0, &[0xeb, 0x01]), "SBC #$01");
        assert!(!decode(0, &[0xeb, 0x01]).unwrap().documented);
        assert!(decode(0, &[0xe9, 0x01]).unwrap().documented);
        assert!(!decode(0, &[0x1a]).unwrap().documented);
        assert!(decode(0, &[0xea]).unwrap().documented);
    }

    #[test]
    fn jam_encodings_are_one_byte() {
        for opcode in [
            0x02, 0x12, 0x22, 0x32, 0x42, 0x52, 0x62, 0x72, 0x92, 0xb2, 0xd2, 0xf2,
        ] {
            let bytes = [opcode, 0xff, 0xff];
            let row = decode(0, &bytes).unwrap();
            assert_eq!((row.text.as_str(), row.bytes.len()), ("JAM", 1));
            assert_eq!(row.flow, Flow::Jam);
        }
    }

    #[test]
    fn every_opcode_decodes_with_its_mode_length() {
        let mut undocumented = 0;
        for byte in 0..=255_u8 {
            let bytes = [byte, 0x34, 0x12];
            let row = decode(0x1000, &bytes).expect("every opcode has an encoding");
            assert_eq!(row.bytes.len(), instruction_len(byte));
            assert_eq!(row.bytes[0], byte);
            assert!(row.text.starts_with(row.mnemonic));
            // One byte short of the length asks for more bytes.
            assert_eq!(decode(0x1000, &bytes[..row.bytes.len() - 1]), None);
            undocumented += usize::from(!row.documented);
        }
        // 151 documented opcodes, the rest are undocumented.
        assert_eq!(undocumented, 256 - 151);
    }
}

#[cfg(test)]
mod ricoh_tests {
    use super::*;

    #[test]
    fn marks_nmos_aliases_without_changing_shared_text() {
        let nop = decode(0xc000, &[0xea]).unwrap();
        let alias = decode(0xc000, &[0x1a]).unwrap();
        let compound = decode(0xc000, &[0x07, 0x10]).unwrap();
        assert_eq!(nop.marked_text(), "NOP");
        assert_eq!(alias.text, "NOP");
        assert_eq!(alias.marked_text(), "*NOP");
        assert_eq!(compound.marked_text(), "*SLO $10");
        assert_eq!(
            decode(0xc000, &[0xe9, 1]).unwrap().marked_text(),
            "SBC #$01"
        );
        assert_eq!(
            decode(0xc000, &[0xeb, 1]).unwrap().marked_text(),
            "*SBC #$01"
        );
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Decode a snapshot of T-11 instruction words, without touching a live bus.
//!
//! The instruction set is the one of `top-t11`: the PDP-11 base set with
//! `XOR`, `SOB`, `SXT`, `RTT`, `MFPT`, `MTPS` and `MFPS`, and without `MARK`,
//! multiplication and floating point.
//!
//! - The text has the DEC mnemonics and operand forms, but hexadecimal
//!   numbers with a `$`, as the addresses of a debugger: `MOV #$15A0,@#$1480`.
//! - An operand relative to `PC` shows the address that it leads to:
//!   `TST $8180`, and `TST @$8180` for the deferred form.
//! - A word that is no instruction decodes as `.WORD`.
//! - An instruction has one to three words: the operation, and one more for
//!   each operand that is an index, an address or a number.

use alloc::{format, string::String, vec::Vec};

/// What an instruction does to the flow of control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flow {
    /// Falls through.
    Plain,
    /// `JSR`, or a trap instruction: the code behind it runs after a return.
    Call,
    /// `RTS`, `RTI` or `RTT`.
    Return,
    /// `JMP` or `BR`.
    Jump,
    /// A conditional branch or `SOB`.
    Branch,
}

/// One decoded instruction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub pc: u16,
    /// Address of the instruction behind it.
    pub next: u16,
    pub bytes: Vec<u8>,
    pub text: String,
    /// The static target of a branch, a jump or a call.
    pub target: Option<u16>,
    pub flow: Flow,
}

struct Reader<P> {
    at: u16,
    bytes: Vec<u8>,
    peek: P,
}

impl<P: FnMut(u16) -> Option<u8>> Reader<P> {
    fn word(&mut self) -> Option<u16> {
        let pair = [(self.peek)(self.at)?, (self.peek)(self.at.wrapping_add(1))?];
        self.at = self.at.wrapping_add(2);
        self.bytes.extend_from_slice(&pair);
        Some(u16::from_le_bytes(pair))
    }

    /// The operand in the low six bits, and the address of a direct one that
    /// does not depend on a register.
    fn operand(&mut self, field: u16) -> Option<(String, Option<u16>)> {
        let (mode, register) = (field >> 3 & 7, field & 7);
        let name = REGISTERS[usize::from(register)];
        let deferred = if mode & 1 == 0 { "" } else { "@" };
        let text = match mode {
            0 => name.into(),
            1 => format!("({name})"),
            2 if register == 7 => format!("#${:04X}", self.word()?),
            3 if register == 7 => {
                let address = self.word()?;
                return Some((format!("@#${address:04X}"), Some(address)));
            }
            2 | 3 => format!("{deferred}({name})+"),
            4 | 5 => format!("{deferred}-({name})"),
            _ => {
                let offset = self.word()?;
                if register == 7 {
                    let address = self.at.wrapping_add(offset);
                    let direct = (mode == 6).then_some(address);
                    return Some((format!("{deferred}${address:04X}"), direct));
                }
                format!("{deferred}${offset:04X}({name})")
            }
        };
        Some((text, None))
    }
}

const REGISTERS: [&str; 8] = ["R0", "R1", "R2", "R3", "R4", "R5", "SP", "PC"];

/// The branches by bit 15 and bits 10 to 8. There is none at 0.
const BRANCHES: [&str; 16] = [
    "", "BR", "BNE", "BEQ", "BGE", "BLT", "BGT", "BLE", "BPL", "BMI", "BHI", "BLOS", "BVC", "BVS",
    "BCC", "BCS",
];

/// Operations with one operand, from octal 50. They have a byte form.
const SINGLE: [&str; 12] = [
    "CLR", "COM", "INC", "DEC", "NEG", "ADC", "SBC", "TST", "ROR", "ROL", "ASR", "ASL",
];

/// Operations with two operands, from octal 1. They have a byte form.
const DOUBLE: [&str; 5] = ["MOV", "CMP", "BIT", "BIC", "BIS"];

/// Decodes the instruction at an even address. `None` at an odd address, or
/// when `peek` has no byte.
#[must_use]
pub fn decode(pc: u16, peek: impl FnMut(u16) -> Option<u8>) -> Option<Row> {
    if pc & 1 != 0 {
        return None;
    }
    let mut reader = Reader {
        at: pc,
        bytes: Vec::new(),
        peek,
    };
    let code = reader.word()?;
    let (text, target, flow) = instruction(code, &mut reader)?;
    Some(Row {
        pc,
        next: reader.at,
        bytes: reader.bytes,
        text,
        target,
        flow,
    })
}

/// Decodes up to `rows` instructions. Ends early where `peek` has no byte.
#[must_use]
pub fn listing(pc: u16, rows: usize, mut peek: impl FnMut(u16) -> Option<u8>) -> Vec<Row> {
    let mut pc = pc;
    (0..rows)
        .map_while(|_| {
            let row = decode(pc, &mut peek)?;
            pc = row.next;
            Some(row)
        })
        .collect()
}

/// Whether the first word of an instruction is `RTS`, `RTI` or `RTT`.
#[must_use]
pub const fn returns(code: u16) -> bool {
    matches!(code, 2 | 6 | 0o200..=0o207)
}

type Parts = (String, Option<u16>, Flow);

fn instruction<P: FnMut(u16) -> Option<u8>>(code: u16, reader: &mut Reader<P>) -> Option<Parts> {
    let byte = if code & 0x8000 == 0 { "" } else { "B" };
    let group = code >> 12 & 7;
    if (1..=6).contains(&group) {
        let (source, _) = reader.operand(code >> 6)?;
        let (destination, _) = reader.operand(code)?;
        let name = match (group, byte) {
            (6, "") => "ADD".into(),
            (6, _) => "SUB".into(),
            _ => format!("{}{byte}", DOUBLE[usize::from(group - 1)]),
        };
        return Some(plain(format!("{name} {source},{destination}")));
    }
    let register = REGISTERS[usize::from(code >> 6 & 7)];
    match code >> 9 {
        0o074 => {
            let (destination, _) = reader.operand(code)?;
            return Some(plain(format!("XOR {register},{destination}")));
        }
        0o077 => {
            let to = reader.at.wrapping_sub((code & 0x3f) * 2);
            let text = format!("SOB {register},${to:04X}");
            return Some((text, Some(to), Flow::Branch));
        }
        0o004 if code & 0o70 != 0 => {
            let (destination, target) = reader.operand(code)?;
            let text = format!("JSR {register},{destination}");
            return Some((text, target, Flow::Call));
        }
        _ if group == 7 => return Some(unknown(code)),
        _ => {}
    }
    let branch = BRANCHES[usize::from(code >> 12 & 8 | code >> 8 & 7)];
    if code & 0x7800 == 0 && !branch.is_empty() {
        let [low, _] = code.to_le_bytes();
        let words = i16::from(i8::from_ne_bytes([low]));
        let to = reader.at.wrapping_add_signed(words * 2);
        let flow = if branch == "BR" {
            Flow::Jump
        } else {
            Flow::Branch
        };
        return Some((format!("{branch} ${to:04X}"), Some(to), flow));
    }
    let single = match code >> 6 {
        operation @ (0o050..=0o063 | 0o1050..=0o1063) => {
            let name = SINGLE[usize::from((operation & 0o77) - 0o50)];
            format!("{name}{byte}")
        }
        0o003 => "SWAB".into(),
        0o067 => "SXT".into(),
        0o1064 => "MTPS".into(),
        0o1067 => "MFPS".into(),
        0o001 if code & 0o70 != 0 => {
            let (destination, target) = reader.operand(code)?;
            return Some((format!("JMP {destination}"), target, Flow::Jump));
        }
        _ => return Some(alone(code)),
    };
    let (operand, _) = reader.operand(code)?;
    Some(plain(format!("{single} {operand}")))
}

/// The instructions that are one word without an address.
fn alone(code: u16) -> Parts {
    let (text, flow) = match code {
        0 => ("HALT".into(), Flow::Plain),
        1 => ("WAIT".into(), Flow::Plain),
        2 => ("RTI".into(), Flow::Return),
        3 => ("BPT".into(), Flow::Call),
        4 => ("IOT".into(), Flow::Call),
        5 => ("RESET".into(), Flow::Plain),
        6 => ("RTT".into(), Flow::Return),
        7 => ("MFPT".into(), Flow::Plain),
        0o200..=0o207 => {
            let register = REGISTERS[usize::from(code & 7)];
            (format!("RTS {register}"), Flow::Return)
        }
        0o240..=0o277 => (flags(code), Flow::Plain),
        0o104_000..=0o104_377 => (format!("EMT ${:02X}", code & 0xff), Flow::Call),
        0o104_400..=0o104_777 => (format!("TRAP ${:02X}", code & 0xff), Flow::Call),
        _ => return unknown(code),
    };
    (text, None, flow)
}

/// The instructions that clear or set condition codes, one bit for each.
fn flags(code: u16) -> String {
    let set = code & 0o20 != 0;
    match code & 0o17 {
        0 => "NOP".into(),
        0o17 if set => "SCC".into(),
        0o17 => "CCC".into(),
        bits => {
            let verb = if set { "SE" } else { "CL" };
            let names: Vec<_> = [(8, 'N'), (4, 'Z'), (2, 'V'), (1, 'C')]
                .into_iter()
                .filter(|(bit, _)| bits & bit != 0)
                .map(|(_, flag)| format!("{verb}{flag}"))
                .collect();
            names.join("!")
        }
    }
}

fn plain(text: String) -> Parts {
    (text, None, Flow::Plain)
}

fn unknown(code: u16) -> Parts {
    plain(format!(".WORD ${code:04X}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes words at 8000.
    fn row(words: &[u16]) -> Row {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let row = decode(0x8000, |at| {
            bytes.get(usize::from(at.wrapping_sub(0x8000))).copied()
        });
        let row = row.expect("complete instruction");
        assert_eq!(row.bytes, bytes, "{}", row.text);
        assert_eq!(usize::from(row.next), 0x8000 + bytes.len());
        row
    }

    #[test]
    fn operands_use_the_dec_forms() {
        for (words, text) in [
            (&[0o010_001][..], "MOV R0,R1"),
            (&[0o011_213], "MOV (R2),(R3)"),
            (&[0o012_324], "MOV (R3)+,(R4)+"),
            (&[0o113_546], "MOVB @(R5)+,-(SP)"),
            (&[0o025_102], "CMP @-(R1),R2"),
            (&[0o016_503, 0x0012], "MOV $0012(R5),R3"),
            (&[0o017_503, 0xfffe], "MOV @$FFFE(R5),R3"),
            (&[0o012_737, 0x15a0, 0x1480], "MOV #$15A0,@#$1480"),
            (&[0o005_767, 0x0010], "TST $8014"),
            (&[0o005_777, 0xfffc], "TST @$8000"),
        ] {
            assert_eq!(row(words).text, text);
        }
    }

    #[test]
    fn every_group_has_its_name() {
        for (word, text) in [
            (0o032_211, "BIT (R2)+,(R1)"),
            (0o142_011, "BICB (R0)+,(R1)"),
            (0o060_102, "ADD R1,R2"),
            (0o160_102, "SUB R1,R2"),
            (0o074_102, "XOR R1,R2"),
            (0o000_302, "SWAB R2"),
            (0o005_002, "CLR R2"),
            (0o105_702, "TSTB R2"),
            (0o006_302, "ASL R2"),
            (0o006_702, "SXT R2"),
            (0o106_402, "MTPS R2"),
            (0o106_702, "MFPS R2"),
            (0, "HALT"),
            (7, "MFPT"),
            (0o240, "NOP"),
            (0o241, "CLC"),
            (0o263, "SEV!SEC"),
            (0o257, "CCC"),
            (0o277, "SCC"),
        ] {
            let row = row(&[word]);
            assert_eq!((row.text.as_str(), row.flow), (text, Flow::Plain));
        }
        // `MARK`, a multiplication, a floating-point operation, a jump to a
        // register, and a hole.
        for word in [0o006_401, 0o070_102, 0o170_011, 0o000_102, 0o000_010] {
            assert_eq!(row(&[word]).text, format!(".WORD ${word:04X}"));
        }
    }

    #[test]
    fn flow_and_targets_follow_the_word() {
        for (words, text, target, flow) in [
            (&[0o000_401][..], "BR $8004", Some(0x8004), Flow::Jump),
            (&[0o001_376], "BNE $7FFE", Some(0x7ffe), Flow::Branch),
            (&[0o103_401], "BCS $8004", Some(0x8004), Flow::Branch),
            (&[0o077_201], "SOB R2,$8000", Some(0x8000), Flow::Branch),
            (
                &[0o004_737, 0x9000],
                "JSR PC,@#$9000",
                Some(0x9000),
                Flow::Call,
            ),
            (&[0o004_567, 4], "JSR R5,$8008", Some(0x8008), Flow::Call),
            (&[0o004_711], "JSR PC,(R1)", None, Flow::Call),
            (
                &[0o000_137, 0x8180],
                "JMP @#$8180",
                Some(0x8180),
                Flow::Jump,
            ),
            (&[0o000_177, 0], "JMP @$8004", None, Flow::Jump),
            (&[0o000_207], "RTS PC", None, Flow::Return),
            (&[2], "RTI", None, Flow::Return),
            (&[0o104_422], "TRAP $12", None, Flow::Call),
        ] {
            let row = row(words);
            assert_eq!(
                (row.text.as_str(), row.target, row.flow),
                (text, target, flow)
            );
        }
    }

    #[test]
    fn a_listing_ends_with_the_storage() {
        let bytes = [0xa0, 0x00, 0xdf, 0x15, 0x01, 0x00];
        let peek = |at: u16| bytes.get(usize::from(at)).copied();
        let rows = listing(0, 5, peek);
        // The last instruction needs one more word.
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "NOP");
        assert_eq!(decode(1, peek), None);
    }

    #[test]
    fn every_word_decodes() {
        for code in 0..=u16::MAX {
            let bytes = code.to_le_bytes();
            let row = decode(0, |at| {
                Some(bytes.get(usize::from(at)).copied().unwrap_or(0))
            });
            let row = row.unwrap();
            assert!((2..=6).contains(&row.bytes.len()));
            assert_eq!(row.flow == Flow::Return, returns(code));
        }
    }
}

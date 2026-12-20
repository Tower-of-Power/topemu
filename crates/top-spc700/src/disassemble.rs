// SPDX-License-Identifier: MPL-2.0
//! SPC700 listing templates from the instruction matrix in the crate header.

use alloc::{format, string::String};

/// Whether `opcode` is an SPC700 subroutine call (`CALL`, `PCALL`, or `TCALL`).
#[must_use]
pub const fn is_call(opcode: u8) -> bool {
    matches!(opcode, 0x3f | 0x4f) || opcode & 0x0f == 0x01
}

/// Whether `opcode` returns from a call or break (`RET` or `RETI`).
#[must_use]
pub const fn is_return(opcode: u8) -> bool {
    matches!(opcode, 0x6f | 0x7f)
}

/// Whether `opcode` is the SPC700 software break (`BRK`).
#[must_use]
pub const fn is_software_interrupt(opcode: u8) -> bool {
    opcode == 0x0f
}

/// Whether `opcode` enters a dormant halt state (`SLEEP` or `STOP`).
#[must_use]
pub const fn is_dormant(opcode: u8) -> bool {
    matches!(opcode, 0xef | 0xff)
}

/// Byte length (`1..=3`) of the SPC700 instruction starting with `opcode`.
///
/// # Panics
///
/// Never panics by construction; `TEMPLATES` has 256 entries indexed by `u8`.
#[must_use]
pub fn instruction_len(opcode: u8) -> u8 {
    template_len(TEMPLATES[usize::from(opcode)]).unwrap_or(1)
}

fn template_len(template: &str) -> Option<u8> {
    let mut len = 1u8;
    for token in template.split('@').skip(1) {
        len = len.max(match token.as_bytes().first()? {
            b'w' | b'b' | b'2' => 3,
            b'd' if template.contains("@i") => 3,
            b'd' | b'i' | b'1' => 2,
            b'r' => {
                if template.contains("@d") {
                    3
                } else {
                    2
                }
            }
            _ => return None,
        });
    }
    Some(len)
}

/// Decode one complete instruction and return the byte count and listing text.
///
/// # Panics
///
/// Never panics by construction; `TEMPLATES` has 256 entries indexed by `u8`.
#[must_use]
pub fn decode(pc: u16, bytes: &[u8]) -> Option<(u8, String)> {
    let (&opcode, operands) = bytes.split_first()?;
    let template = TEMPLATES[usize::from(opcode)];
    let len = template_len(template)?;
    let mut tokens = template.split('@');
    let mut text = String::from(tokens.next()?);
    for token in tokens {
        let (&kind, suffix) = token.as_bytes().split_first()?;
        let first = *operands.first()?;
        let operand = match kind {
            b'w' | b'b' => {
                let word = u16::from_le_bytes([first, *operands.get(1)?]);
                if kind == b'w' {
                    format!("${word:04X}")
                } else {
                    format!("${:04X}.{}", word & 0x1fff, word >> 13)
                }
            }
            b'd' if template.contains("@i") => format!("${:02X}", operands.get(1)?),
            b'2' => format!("${:02X}", operands.get(1)?),
            b'r' => {
                let offset = *bytes.get(usize::from(len - 1))?;
                let target = pc
                    .wrapping_add(u16::from(len))
                    .wrapping_add_signed(i16::from(i8::from_ne_bytes([offset])));
                format!("${target:04X}")
            }
            _ => format!("${first:02X}"),
        };
        text.push_str(&operand);
        text.push_str(core::str::from_utf8(suffix).ok()?);
    }
    Some((len, text))
}

#[rustfmt::skip]
const TEMPLATES: [&str; 256] = [
    "NOP", "TCALL 0", "SET1 @d.0", "BBS @d.0,@r", "OR A,@d", "OR A,@w", "OR A,(X)", "OR A,[@d+X]", "OR A,#@i", "OR @2,@1", "OR1 C,@b", "ASL @d", "ASL @w", "PUSH PSW", "TSET1 @w", "BRK",
    "BPL @r", "TCALL 1", "CLR1 @d.0", "BBC @d.0,@r", "OR A,@d+X", "OR A,@w+X", "OR A,@w+Y", "OR A,[@d]+Y", "OR @d,#@i", "OR (X),(Y)", "DECW @d", "ASL @d+X", "ASL A", "DEC X", "CMP X,@w", "JMP [@w+X]",
    "CLRP", "TCALL 2", "SET1 @d.1", "BBS @d.1,@r", "AND A,@d", "AND A,@w", "AND A,(X)", "AND A,[@d+X]", "AND A,#@i", "AND @2,@1", "OR1 C,/@b", "ROL @d", "ROL @w", "PUSH A", "CBNE @d,@r", "BRA @r",
    "BMI @r", "TCALL 3", "CLR1 @d.1", "BBC @d.1,@r", "AND A,@d+X", "AND A,@w+X", "AND A,@w+Y", "AND A,[@d]+Y", "AND @d,#@i", "AND (X),(Y)", "INCW @d", "ROL @d+X", "ROL A", "INC X", "CMP X,@d", "CALL @w",
    "SETP", "TCALL 4", "SET1 @d.2", "BBS @d.2,@r", "EOR A,@d", "EOR A,@w", "EOR A,(X)", "EOR A,[@d+X]", "EOR A,#@i", "EOR @2,@1", "AND1 C,@b", "LSR @d", "LSR @w", "PUSH X", "TCLR1 @w", "PCALL @i",
    "BVC @r", "TCALL 5", "CLR1 @d.2", "BBC @d.2,@r", "EOR A,@d+X", "EOR A,@w+X", "EOR A,@w+Y", "EOR A,[@d]+Y", "EOR @d,#@i", "EOR (X),(Y)", "CMPW YA,@d", "LSR @d+X", "LSR A", "MOV X,A", "CMP Y,@w", "JMP @w",
    "CLRC", "TCALL 6", "SET1 @d.3", "BBS @d.3,@r", "CMP A,@d", "CMP A,@w", "CMP A,(X)", "CMP A,[@d+X]", "CMP A,#@i", "CMP @2,@1", "AND1 C,/@b", "ROR @d", "ROR @w", "PUSH Y", "DBNZ @d,@r", "RET",
    "BVS @r", "TCALL 7", "CLR1 @d.3", "BBC @d.3,@r", "CMP A,@d+X", "CMP A,@w+X", "CMP A,@w+Y", "CMP A,[@d]+Y", "CMP @d,#@i", "CMP (X),(Y)", "ADDW YA,@d", "ROR @d+X", "ROR A", "MOV A,X", "CMP Y,@d", "RETI",
    "SETC", "TCALL 8", "SET1 @d.4", "BBS @d.4,@r", "ADC A,@d", "ADC A,@w", "ADC A,(X)", "ADC A,[@d+X]", "ADC A,#@i", "ADC @2,@1", "EOR1 C,@b", "DEC @d", "DEC @w", "MOV Y,#@i", "POP PSW", "MOV @d,#@i",
    "BCC @r", "TCALL 9", "CLR1 @d.4", "BBC @d.4,@r", "ADC A,@d+X", "ADC A,@w+X", "ADC A,@w+Y", "ADC A,[@d]+Y", "ADC @d,#@i", "ADC (X),(Y)", "SUBW YA,@d", "DEC @d+X", "DEC A", "MOV X,SP", "DIV YA,X", "XCN A",
    "EI", "TCALL A", "SET1 @d.5", "BBS @d.5,@r", "SBC A,@d", "SBC A,@w", "SBC A,(X)", "SBC A,[@d+X]", "SBC A,#@i", "SBC @2,@1", "MOV1 C,@b", "INC @d", "INC @w", "CMP Y,#@i", "POP A", "MOV (X)+,A",
    "BCS @r", "TCALL B", "CLR1 @d.5", "BBC @d.5,@r", "SBC A,@d+X", "SBC A,@w+X", "SBC A,@w+Y", "SBC A,[@d]+Y", "SBC @d,#@i", "SBC (X),(Y)", "MOVW YA,@d", "INC @d+X", "INC A", "MOV SP,X", "DAS A", "MOV A,(X)+",
    "DI", "TCALL C", "SET1 @d.6", "BBS @d.6,@r", "MOV @d,A", "MOV @w,A", "MOV (X),A", "MOV [@d+X],A", "CMP X,#@i", "MOV @w,X", "MOV1 @b,C", "MOV @d,Y", "MOV @w,Y", "MOV X,#@i", "POP X", "MUL YA",
    "BNE @r", "TCALL D", "CLR1 @d.6", "BBC @d.6,@r", "MOV @d+X,A", "MOV @w+X,A", "MOV @w+Y,A", "MOV [@d]+Y,A", "MOV @d,X", "MOV @d+Y,X", "MOVW @d,YA", "MOV @d+X,Y", "DEC Y", "MOV A,Y", "CBNE @d+X,@r", "DAA A",
    "CLRV", "TCALL E", "SET1 @d.7", "BBS @d.7,@r", "MOV A,@d", "MOV A,@w", "MOV A,(X)", "MOV A,[@d+X]", "MOV A,#@i", "MOV X,@w", "NOT1 @b", "MOV Y,@d", "MOV Y,@w", "NOTC", "POP Y", "SLEEP",
    "BEQ @r", "TCALL F", "CLR1 @d.7", "BBC @d.7,@r", "MOV A,@d+X", "MOV A,@w+X", "MOV A,@w+Y", "MOV A,[@d]+Y", "MOV X,@d", "MOV X,@d+Y", "MOV @2,@1", "MOV Y,@d+X", "INC Y", "MOV Y,A", "DBNZ Y,@r", "STOP",
];

// SPDX-License-Identifier: MPL-2.0
//! Disassembler, built on the encoding table of [`crate::table`]. Intel
//! names, destination first. Undefined opcodes print as data (U-4361).

use core::fmt;

use crate::{
    regs::Seg,
    table::{FORMS, Form, modrm_bytes, trailing_bytes},
};

/// Prefix bytes decoded in front of one opcode. A longer run prints as data;
/// the processor itself has no limit.
pub const MAX_PREFIXES: u8 = 8;

/// One decoded instruction. Its text is the [`fmt::Display`] form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    /// Offset of the first byte in the code segment.
    pub ip: u16,
    /// Bytes from the first prefix to the last operand byte.
    pub len: u8,
    pub opcode: u8,
    /// Segment override in effect.
    pub segment: Option<Seg>,
    pub lock: bool,
    /// Repeat prefix byte in effect, `0xF2` or `0xF3`.
    pub repeat: Option<u8>,
    /// The `ModRM` byte, zero when the opcode has none.
    pub modrm: u8,
    /// Displacement of the `ModRM` field, sign-extended.
    pub displacement: u16,
    /// Up to four trailing bytes, low byte first.
    pub immediate: u32,
    /// The bytes are only prefixes, [`MAX_PREFIXES`] of them.
    pub prefixes_only: bool,
}

/// Decode the instruction at `ip`. `read` returns the byte at an offset of
/// the code segment and is called once per byte, in order.
#[must_use]
pub fn decode(ip: u16, mut read: impl FnMut(u16) -> u8) -> Instruction {
    let mut len = 0u8;
    let mut next = || {
        let byte = read(ip.wrapping_add(u16::from(len)));
        len += 1;
        byte
    };
    let mut found = Instruction {
        ip,
        len: 0,
        opcode: 0,
        segment: None,
        lock: false,
        repeat: None,
        modrm: 0,
        displacement: 0,
        immediate: 0,
        prefixes_only: true,
    };
    for _ in 0..=MAX_PREFIXES {
        let byte = next();
        found.opcode = byte;
        match byte {
            0x26 | 0x2e | 0x36 | 0x3e => found.segment = Some(Seg::from_bits(byte >> 3)),
            0xf0 => found.lock = true,
            0xf2 | 0xf3 => found.repeat = Some(byte),
            _ => {
                found.prefixes_only = false;
                break;
            }
        }
    }
    if !found.prefixes_only {
        if FORMS[usize::from(found.opcode)].has_modrm() {
            found.modrm = next();
            found.displacement = match modrm_bytes(found.modrm) {
                2 => next() as i8 as u16,
                3 => {
                    let low = next();
                    u16::from_le_bytes([low, next()])
                }
                _ => 0,
            };
        }
        for index in 0..trailing_bytes(found.opcode, found.field()) {
            found.immediate |= u32::from(next()) << (8 * index);
        }
    }
    found.len = len;
    found
}

const BYTE_REGISTERS: [&str; 8] = ["al", "cl", "dl", "bl", "ah", "ch", "dh", "bh"];
const WORD_REGISTERS: [&str; 8] = ["ax", "cx", "dx", "bx", "sp", "bp", "si", "di"];
const SEGMENTS: [&str; 4] = ["es", "cs", "ss", "ds"];
const ADDRESSES: [&str; 8] = ["bx+si", "bx+di", "bp+si", "bp+di", "si", "di", "bp", "bx"];
const ARITHMETIC: [&str; 8] = ["add", "or", "adc", "sbb", "and", "sub", "xor", "cmp"];
const SHIFTS: [&str; 8] = ["rol", "ror", "rcl", "rcr", "shl", "shr", "shl", "sar"];
const GROUP3: [&str; 8] = ["test", "db", "not", "neg", "mul", "imul", "div", "idiv"];
const CONDITIONS: [&str; 16] = [
    "jo", "jno", "jb", "jnb", "jz", "jnz", "jbe", "ja", "js", "jns", "jp", "jnp", "jl", "jge",
    "jle", "jg",
];

/// Name of a one-byte instruction, or of one whose operand is only an
/// immediate, where the opcode alone names it.
const fn plain_name(opcode: u8) -> &'static str {
    match opcode {
        0x27 => "daa",
        0x2f => "das",
        0x37 => "aaa",
        0x3f => "aas",
        0x60 => "pusha",
        0x61 => "popa",
        0x6c => "insb",
        0x6d => "insw",
        0x6e => "outsb",
        0x6f => "outsw",
        0x90 => "nop",
        0x98 => "cbw",
        0x99 => "cwd",
        0x9b => "wait",
        0x9c => "pushf",
        0x9d => "popf",
        0x9e => "sahf",
        0x9f => "lahf",
        0xa4 => "movsb",
        0xa5 => "movsw",
        0xa6 => "cmpsb",
        0xa7 => "cmpsw",
        0xaa => "stosb",
        0xab => "stosw",
        0xac => "lodsb",
        0xad => "lodsw",
        0xae => "scasb",
        0xaf => "scasw",
        0xc3 => "ret",
        0xc9 => "leave",
        0xcb => "retf",
        0xcc => "int3",
        0xce => "into",
        0xcf => "iret",
        0xd6 => "salc",
        0xd7 => "xlat",
        0xf4 => "hlt",
        0xf5 => "cmc",
        0xf8 => "clc",
        0xf9 => "stc",
        0xfa => "cli",
        0xfb => "sti",
        0xfc => "cld",
        0xfd => "std",
        _ => "db",
    }
}

impl Instruction {
    /// Offset of the instruction that follows.
    #[must_use]
    pub const fn next_ip(&self) -> u16 {
        self.ip.wrapping_add(self.len as u16)
    }

    /// Register field of the `ModRM` byte.
    const fn field(&self) -> u8 {
        (self.modrm >> 3) & 7
    }

    const fn wide(&self) -> bool {
        self.opcode & 1 != 0
    }

    const fn memory(&self) -> bool {
        self.modrm < 0xc0
    }

    /// Target of a relative transfer.
    #[must_use]
    pub const fn relative_target(&self) -> Option<u16> {
        match FORMS[self.opcode as usize] {
            Form::Rel8 => Some(
                self.next_ip()
                    .wrapping_add(self.immediate as u8 as i8 as u16),
            ),
            Form::Rel16 => Some(self.next_ip().wrapping_add(self.immediate as u16)),
            _ => None,
        }
    }

    fn override_name(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.segment {
            Some(seg) => write!(f, "{}:", SEGMENTS[seg as usize]),
            None => Ok(()),
        }
    }

    /// The `ModRM` operand. `size` names the operand size of a memory
    /// operand that no register operand implies.
    fn operand(&self, f: &mut fmt::Formatter<'_>, wide: bool, size: &str) -> fmt::Result {
        let rm = usize::from(self.modrm & 7);
        if !self.memory() {
            return f.write_str(register(rm, wide));
        }
        f.write_str(size)?;
        self.override_name(f)?;
        match (self.modrm >> 6, rm) {
            (0, 6) => write!(f, "[{:#06x}]", self.displacement),
            (0, _) => write!(f, "[{}]", ADDRESSES[rm]),
            _ => {
                let signed = self.displacement as i16;
                let sign = if signed < 0 { '-' } else { '+' };
                write!(f, "[{}{sign}{:#x}]", ADDRESSES[rm], signed.unsigned_abs())
            }
        }
    }

    fn string(&self) -> bool {
        matches!(self.opcode, 0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf)
    }

    /// `ModRM` opcodes with a second operand that is not the register field.
    fn single_operand(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let field = usize::from(self.field());
        let wide = self.wide();
        let size = if wide { "word " } else { "byte " };
        match self.opcode {
            0x8c => {
                f.write_str("mov ")?;
                self.operand(f, true, "")?;
                write!(f, ",{}", SEGMENTS[field & 3])
            }
            0x8d | 0xc4 | 0xc5 | 0x62 => {
                let name = match self.opcode {
                    0x8d => "lea",
                    0xc4 => "les",
                    0xc5 => "lds",
                    _ => "bound",
                };
                write!(f, "{name} {},", WORD_REGISTERS[field])?;
                self.operand(f, true, "")
            }
            0x8e => {
                write!(f, "mov {},", SEGMENTS[field & 3])?;
                self.operand(f, true, "")
            }
            0x8f => {
                f.write_str("pop ")?;
                self.operand(f, true, "word ")
            }
            0xd0..=0xd3 => {
                write!(f, "{} ", SHIFTS[field])?;
                self.operand(f, wide, size)?;
                f.write_str(if self.opcode < 0xd2 { ",1" } else { ",cl" })
            }
            _ => {
                // Only INC and DEC have a byte form.
                let (name, wide, size) = match field {
                    0 => ("inc", wide, size),
                    1 => ("dec", wide, size),
                    2 => ("call", true, "word "),
                    3 => ("call far", true, ""),
                    4 => ("jmp", true, "word "),
                    5 => ("jmp far", true, ""),
                    6 => ("push", true, "word "),
                    _ => return write!(f, "db {:#04x},{:#04x}", self.opcode, self.modrm),
                };
                write!(f, "{name} ")?;
                self.operand(f, wide, size)
            }
        }
    }

    /// Opcodes without a `ModRM` byte whose operands are registers named by
    /// the opcode, or implied.
    fn implied(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let low = usize::from(self.opcode & 7);
        let segment = SEGMENTS[usize::from((self.opcode >> 3) & 3)];
        match self.opcode {
            0x06 | 0x0e | 0x16 | 0x1e => write!(f, "push {segment}"),
            0x07 | 0x17 | 0x1f => write!(f, "pop {segment}"),
            0x40..=0x47 => write!(f, "inc {}", WORD_REGISTERS[low]),
            0x48..=0x4f => write!(f, "dec {}", WORD_REGISTERS[low]),
            0x50..=0x57 => write!(f, "push {}", WORD_REGISTERS[low]),
            0x58..=0x5f => write!(f, "pop {}", WORD_REGISTERS[low]),
            0x91..=0x97 => write!(f, "xchg ax,{}", WORD_REGISTERS[low]),
            0xec | 0xed => write!(f, "in {},dx", register(0, self.wide())),
            0xee | 0xef => write!(f, "out dx,{}", register(0, self.wide())),
            _ => {
                f.write_str(plain_name(self.opcode))?;
                // The string source and XLAT take an override without
                // showing an operand.
                match self.segment {
                    Some(seg) if self.string() || self.opcode == 0xd7 => {
                        write!(f, " {}:", SEGMENTS[seg as usize])
                    }
                    _ => Ok(()),
                }
            }
        }
    }

    fn immediate_only(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.immediate;
        let accumulator = register(0, self.wide());
        match self.opcode {
            0x68 => write!(f, "push {value:#06x}"),
            0x6a => write!(f, "push {:#06x}", value as u8 as i8 as u16),
            0xc2 => write!(f, "ret {value:#06x}"),
            0xca => write!(f, "retf {value:#06x}"),
            0xcd => write!(f, "int {value:#04x}"),
            0xd4 => write!(f, "aam {value:#04x}"),
            0xd5 => write!(f, "aad {value:#04x}"),
            0xd8..=0xdf => write!(f, "esc {},{value:#04x}", self.opcode & 7),
            0xe4 | 0xe5 => write!(f, "in {accumulator},{value:#04x}"),
            _ => write!(f, "out {value:#04x},{accumulator}"),
        }
    }
}

const fn register(index: usize, wide: bool) -> &'static str {
    if wide {
        WORD_REGISTERS[index & 7]
    } else {
        BYTE_REGISTERS[index & 7]
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.prefixes_only {
            return write!(f, "db {:#04x}", self.opcode);
        }
        if self.lock {
            f.write_str("lock ")?;
        }
        if let Some(repeat) = self.repeat {
            let compares = matches!(self.opcode, 0xa6 | 0xa7 | 0xae | 0xaf);
            f.write_str(match (repeat, compares) {
                (0xf2, _) => "repne ",
                (_, true) => "repe ",
                _ => "rep ",
            })?;
        }
        let opcode = self.opcode;
        let wide = self.wide();
        let field = usize::from(self.field());
        let size = if wide { "word " } else { "byte " };
        let pair = match opcode {
            0x84 | 0x85 => "test",
            0x86 | 0x87 => "xchg",
            0x88..=0x8b => "mov",
            _ => ARITHMETIC[usize::from(opcode >> 3) & 7],
        };
        match FORMS[usize::from(opcode)] {
            Form::Undefined | Form::Prefix => write!(f, "db {opcode:#04x}"),
            Form::Implied => self.implied(f),
            Form::RmReg => {
                write!(f, "{pair} ")?;
                self.operand(f, wide, "")?;
                write!(f, ",{}", register(field, wide))
            }
            Form::RegRm => {
                write!(f, "{pair} {},", register(field, wide))?;
                self.operand(f, wide, "")
            }
            Form::Rm => self.single_operand(f),
            Form::RmImm => {
                let name = if opcode >= 0xc0 {
                    "mov"
                } else {
                    ARITHMETIC[field]
                };
                write!(f, "{name} ")?;
                self.operand(f, wide, size)?;
                write!(f, ",{:#x}", self.immediate)
            }
            Form::RmImm8 | Form::RmImm16 if matches!(opcode, 0x69 | 0x6b) => {
                write!(f, "imul {},", WORD_REGISTERS[field])?;
                self.operand(f, true, "")?;
                let value = if opcode == 0x6b {
                    self.immediate as u8 as i8 as u16
                } else {
                    self.immediate as u16
                };
                write!(f, ",{value:#x}")
            }
            Form::RmImm8 | Form::RmImm16 => {
                let shift = opcode >= 0xc0;
                write!(
                    f,
                    "{} ",
                    if shift {
                        SHIFTS[field]
                    } else {
                        ARITHMETIC[field]
                    }
                )?;
                self.operand(f, wide, size)?;
                let value = if shift {
                    self.immediate as u16
                } else {
                    self.immediate as u8 as i8 as u16
                };
                write!(f, ",{value:#x}")
            }
            Form::Group3 => {
                if field == 1 {
                    return write!(f, "db {:#04x},{:#04x}", self.opcode, self.modrm);
                }
                write!(f, "{} ", GROUP3[field])?;
                self.operand(f, wide, size)?;
                if field == 0 {
                    write!(f, ",{:#x}", self.immediate)?;
                }
                Ok(())
            }
            Form::AccImm => {
                let name = if opcode >= 0xa8 { "test" } else { pair };
                write!(f, "{name} {},{:#x}", register(0, wide), self.immediate)
            }
            Form::RegImm => {
                let name = register(usize::from(opcode & 7), opcode & 8 != 0);
                write!(f, "mov {name},{:#x}", self.immediate)
            }
            Form::Imm8 | Form::Imm16 => self.immediate_only(f),
            Form::Moffs => {
                let accumulator = register(0, wide);
                let store = opcode & 2 != 0;
                f.write_str("mov ")?;
                if !store {
                    write!(f, "{accumulator},")?;
                }
                self.override_name(f)?;
                write!(f, "[{:#06x}]", self.immediate)?;
                if store {
                    write!(f, ",{accumulator}")?;
                }
                Ok(())
            }
            Form::Rel8 | Form::Rel16 => {
                let name = match opcode {
                    0x70..=0x7f => CONDITIONS[usize::from(opcode & 15)],
                    0xe0 => "loopne",
                    0xe1 => "loope",
                    0xe2 => "loop",
                    0xe3 => "jcxz",
                    0xe8 => "call",
                    _ => "jmp",
                };
                write!(f, "{name} {:#06x}", self.relative_target().unwrap_or(0))
            }
            Form::Far => {
                let name = if opcode == 0x9a { "call" } else { "jmp" };
                let (segment, offset) = (self.immediate >> 16, self.immediate & 0xffff);
                write!(f, "{name} {segment:#06x}:{offset:#06x}")
            }
            Form::Enter => write!(
                f,
                "enter {:#x},{:#x}",
                self.immediate & 0xffff,
                self.immediate >> 16
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::string::{String, ToString};

    use super::{FORMS, Form, decode, modrm_bytes, trailing_bytes};

    fn text(code: &[u8]) -> String {
        let found = decode(0x0100, |at| {
            code.get(usize::from(at - 0x0100)).copied().unwrap_or(0)
        });
        assert_eq!(usize::from(found.len), code.len(), "{code:02x?}");
        found.to_string()
    }

    #[test]
    fn listing() {
        for (code, expected) in [
            (&[0x00, 0xd8][..], "add al,bl"),
            (&[0x3b, 0x46, 0xfe], "cmp ax,[bp-0x2]"),
            (&[0x26, 0x8a, 0x02], "mov al,es:[bp+si]"),
            (&[0x89, 0x1e, 0x34, 0x12], "mov [0x1234],bx"),
            (&[0x83, 0xc4, 0xfe], "add sp,0xfffe"),
            (&[0x80, 0x3f, 0x05], "cmp byte [bx],0x5"),
            (
                &[0xc7, 0x06, 0x10, 0x00, 0x34, 0x12],
                "mov word [0x0010],0x1234",
            ),
            (&[0x6b, 0xcb, 0xfe], "imul cx,bx,0xfffe"),
            (&[0xf7, 0x07, 0x01, 0x00], "test word [bx],0x1"),
            (&[0xf6, 0xf3], "div bl"),
            (&[0xd3, 0xe0], "shl ax,cl"),
            (&[0xc1, 0xe8, 0x04], "shr ax,0x4"),
            (&[0x8e, 0xd0], "mov ss,ax"),
            (&[0x8c, 0xd8], "mov ax,ds"),
            (&[0xc4, 0x3f], "les di,[bx]"),
            (&[0xff, 0x1f], "call far [bx]"),
            (&[0xff, 0xe3], "jmp bx"),
            (&[0xfe, 0x07], "inc byte [bx]"),
            (&[0x36, 0xa2, 0x10, 0x00], "mov ss:[0x0010],al"),
            (&[0xa9, 0x01, 0x00], "test ax,0x1"),
            (&[0xbc, 0x00, 0x20], "mov sp,0x2000"),
            (&[0xf3, 0xa4], "rep movsb"),
            (&[0xf3, 0xa7], "repe cmpsw"),
            (&[0xf2, 0xae], "repne scasb"),
            (&[0x26, 0xad], "lodsw es:"),
            (&[0xeb, 0xfe], "jmp 0x0100"),
            (&[0x75, 0x10], "jnz 0x0112"),
            (&[0xe8, 0x01, 0x00], "call 0x0104"),
            (&[0xea, 0x00, 0x01, 0x00, 0x40], "jmp 0x4000:0x0100"),
            (&[0xc8, 0x10, 0x00, 0x01], "enter 0x10,0x1"),
            (&[0xcd, 0x21], "int 0x21"),
            (&[0xe6, 0xb6], "out 0xb6,al"),
            (&[0xed], "in ax,dx"),
            (&[0x1e], "push ds"),
            (&[0x97], "xchg ax,di"),
            (&[0xcf], "iret"),
            (&[0x0f], "db 0x0f"),
            (&[0xd9, 0x86], "esc 1,0x86"),
            (&[0xfe, 0x36, 0x10, 0x00], "push word [0x0010]"),
        ] {
            assert_eq!(text(code), expected);
        }
    }

    /// Every defined one-byte opcode has a name, and the length is that of
    /// the encoding table for every opcode and `ModRM` byte.
    #[test]
    fn names_and_lengths() {
        for opcode in 0..=0xffu8 {
            let form = FORMS[usize::from(opcode)];
            if form == Form::Prefix {
                continue;
            }
            for modrm in 0..=0xffu8 {
                let found = decode(0, |at| if at == 0 { opcode } else { modrm });
                let mut expected = 1;
                if form.has_modrm() {
                    expected += modrm_bytes(modrm);
                }
                expected += trailing_bytes(opcode, (modrm >> 3) & 7);
                assert_eq!(found.len, expected);
                let undefined_group =
                    matches!((opcode, found.field()), (0xfe | 0xff, 7) | (0xf6 | 0xf7, 1));
                assert_eq!(
                    found.to_string().starts_with("db"),
                    form == Form::Undefined || undefined_group,
                    "{opcode:#04x} {modrm:#04x}"
                );
            }
        }
    }

    /// A run of prefixes ends as data instead of reading for ever.
    #[test]
    fn prefix_run() {
        let found = decode(0, |_| 0x26);
        assert!(found.prefixes_only);
        assert_eq!(found.to_string(), "db 0x26");
    }
}

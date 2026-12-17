// SPDX-License-Identifier: MPL-2.0
use super::{Act, Instruction, Mode, Operand, short, sx};
use core::fmt::{self, Write};

fn register(out: &mut impl Write, code: u8, w: u8) -> fmt::Result {
    let group = code >> 4;
    let n = usize::from((code >> 2) & 3);
    if (4..13).contains(&group) {
        return write!(out, "r{code:02X}h");
    }
    if w != 4 && code & 2 != 0 {
        out.write_char('Q')?;
    }
    if w == 4 {
        out.write_char('X')?;
    }
    if w == 1 && group != 15 {
        out.write_str(["A", "W", "C", "B", "E", "D", "L", "H"][n * 2 + usize::from(code & 1)])?;
    } else {
        out.write_str(if group == 15 {
            ["IX", "IY", "IZ", "SP"][n]
        } else {
            ["WA", "BC", "DE", "HL"][n]
        })?;
        if w == 1 {
            out.write_char(if code & 1 == 0 { 'L' } else { 'H' })?;
        }
    }
    match group {
        0..=3 => write!(out, "{group}"),
        13 => out.write_char('\''),
        _ => Ok(()),
    }
}
impl Instruction<'_> {
    fn address(self, out: &mut impl Write) -> fmt::Result {
        let [lead, b, c, d, ..] = *self.bytes;
        match self.prefix.mode {
            Mode::Abs8 => write!(out, "{b:02X}h"),
            Mode::Abs16 => write!(out, "{c:02X}{b:02X}h"),
            Mode::Abs24 => write!(out, "{d:02X}{c:02X}{b:02X}h"),
            Mode::Ind | Mode::Disp8 => {
                register(out, short(lead, 4), 4)?;
                if self.prefix.mode == Mode::Disp8 {
                    write!(out, "{:+}", b as i8)?;
                }
                Ok(())
            }
            Mode::Index8 | Mode::Index16 => {
                register(out, c, 4)?;
                out.write_char('+')?;
                register(out, d, if b == 3 { 1 } else { 2 })
            }
            _ => {
                if self.prefix.mode == Mode::Pre {
                    out.write_char('-')?;
                }
                register(out, b, 4)?;
                match self.prefix.mode {
                    Mode::Disp16 => write!(out, "{:+}", i16::from_le_bytes([c, d])),
                    Mode::Post => out.write_char('+'),
                    _ => Ok(()),
                }
            }
        }
    }
    fn operand(self, out: &mut impl Write, o: Operand, pc: u32) -> fmt::Result {
        let w = self.form.width;
        let value = self.imm();
        match o {
            Operand::Short | Operand::Reg => register(out, self.reg(o), w),
            Operand::Pair | Operand::Wide => register(out, self.reg(o), w * 2),
            Operand::A => out.write_str("A"),
            Operand::Wa => out.write_str("WA"),
            Operand::Flags => out.write_str("F"),
            Operand::Alt => out.write_str("F'"),
            Operand::Status => out.write_str("SR"),
            Operand::Control => write!(out, "cr{value:02X}h"),
            Operand::Mem => {
                out.write_char('(')?;
                self.address(out)?;
                out.write_char(')')
            }
            Operand::Address => self.address(out),
            Operand::Fixed => write!(out, "({value:04X}h)"),
            Operand::Direct => write!(
                out,
                "({:02X}h)",
                if self.form.act == Act::Ldx {
                    self.bytes[2]
                } else {
                    self.bytes[1]
                }
            ),
            Operand::Pointer | Operand::Source | Operand::Dest => {
                out.write_char('(')?;
                register(out, self.reg(o), 4)?;
                out.write_str(if self.opcode() & 2 == 0 { "+)" } else { "-)" })
            }
            Operand::Literal => write!(
                out,
                "{:X}h",
                if self.form.act == Act::Ldx {
                    u32::from(self.bytes[4])
                } else if self.form.left == Operand::Direct {
                    value >> 8
                } else {
                    value
                }
            ),
            Operand::Small => {
                let n = self.small();
                write!(
                    out,
                    "{}",
                    if n == 0 && matches!(self.form.act, Act::Inc | Act::Dec) {
                        8
                    } else {
                        n
                    }
                )
            }
            Operand::Nibble => write!(out, "{}", value & 15),
            Operand::Condition => out.write_str(
                [
                    "F", "LT", "LE", "ULE", "OV", "MI", "Z", "C", "T", "GE", "GT", "UGT", "NOV",
                    "PL", "NZ", "NC",
                ][usize::from(self.opcode() & 15)],
            ),
            Operand::Rel16 if self.form.act == Act::Ldar => write!(
                out,
                "{:X}h",
                pc.wrapping_sub(1)
                    .wrapping_add(i16::from_le_bytes([self.bytes[2], self.bytes[3]]) as u32)
            ),
            Operand::Rel16 if matches!(self.form.act, Act::Link | Act::Retd) => {
                write!(out, "{}", value as i16)
            }
            Operand::Rel8 | Operand::Rel16 => {
                write!(out, "{:X}h", pc.wrapping_add(sx(value, self.form.inline)))
            }
            Operand::Abs => write!(out, "{value:X}h"),
            Operand::None => Ok(()),
        }
    }
}
/// Format one instruction at `pc`. Returns zero on incomplete input.
/// Illegal encodings consume through the first rejected byte.
/// # Errors
/// Propagates output formatting errors.
pub fn disassemble(pc: u32, input: &[u8], out: &mut impl Write) -> Result<usize, fmt::Error> {
    let Some((decoded, len)) = super::decode_form(input) else {
        return Ok(0);
    };
    let Some((prefix, form)) = decoded else {
        out.write_str("INTUNDEF")?;
        return Ok(len);
    };
    let mut bytes = [0; 10];
    bytes[..len].copy_from_slice(&input[..len]);
    let i = Instruction {
        bytes: &bytes,
        prefix,
        form,
    };
    if form.act == Act::Ei && i.small() == 7 {
        out.write_str("DI")?;
        return Ok(len);
    }
    out.write_str(form.mnemonic)?;
    if form.width == 2
        && (matches!(form.left, Operand::Dest | Operand::Direct | Operand::Fixed)
            || (form.left == Operand::Mem && !matches!(form.right, Operand::Short))
            || (form.right == Operand::Mem && matches!(form.left, Operand::Small))
            || (form.left == Operand::Literal && form.act == Act::Push))
    {
        out.write_str(".W")?;
    }
    for (sep, o) in [(' ', form.left), (',', form.right)] {
        if o != Operand::None {
            out.write_char(sep)?;
            i.operand(out, o, pc.wrapping_add(len as u32))?;
        }
    }
    Ok(len)
}

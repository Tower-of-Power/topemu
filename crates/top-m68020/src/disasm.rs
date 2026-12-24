// SPDX-License-Identifier: MPL-2.0
//! Motorola-syntax instruction listing for the MC68EC020.
//!
//! The opcode, addressing mode, and extension decoders supply the instruction
//! fields. Operand order, sizes and reserved fields follow the Motorola
//! M68000 Family Programmer's Reference Manual, chapters 2, 4 and 6
//! (official, crate reference 2). The EC020 has no enabled coprocessor on
//! CD32, so line A/F words are shown as data. CALLM and RTM are shown with
//! their declared operands regardless of the core's execution support.
//!
//! The 68000 debugger's punctuation, immediate values, register lists and
//! 24-bit PC-relative targets are retained here in lowercase. Full indexed
//! operands use square brackets around the inputs to the indirect read.
//! A suppressed PC prints as `zpc` to identify a program-space operand
//! (official, reference 2, sections 2.2.16–2.2.18).

extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use core::fmt::{self, Display, Formatter};

use crate::{
    decode::{Mnemonic, decode, move_destination},
    ea::{Mode, Size},
    ext::{Displacement, Extension, Index, Indirect},
    second::{
        AlternateMove, BitField, BoundsCheck, CompareAndSwap, ControlMove, FieldValue,
        GeneralRegister, LongArithmetic, module_arguments,
    },
    state::ControlRegister,
};

/// Text and number of input bytes consumed by one disassembly row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Disassembly {
    /// Lowercase Motorola assembly, or a marker for truncated input.
    pub text: String,
    /// Byte length. A truncated row consumes the available bytes.
    pub len: usize,
}

/// Disassemble one instruction starting at `address`.
///
/// Reserved encodings consume only their first word. A short slice produces
/// a marked row and consumes the slice, including a possible partial word.
/// An empty slice produces a marked row of length zero.
#[must_use]
pub fn disassemble(bytes: &[u8], address: u32) -> Disassembly {
    let mut input = Input {
        bytes,
        address,
        pos: 0,
    };
    let result = input
        .word()
        .and_then(|op| match input.instruction(op, decode(op)) {
            Err(DecodeError::Reserved) => {
                input.pos = 2;
                Ok(format!("dc.w ${op:04x}"))
            }
            other => other,
        });
    let text = if let Ok(text) = result {
        text
    } else {
        input.pos = bytes.len();
        "<truncated>".into()
    };
    Disassembly {
        text,
        len: input.pos,
    }
}

#[derive(Clone, Copy, Debug)]
enum DecodeError {
    Short,
    Reserved,
}

type Result<T> = core::result::Result<T, DecodeError>;

struct Input<'a> {
    bytes: &'a [u8],
    address: u32,
    pos: usize,
}

#[derive(Clone, Copy)]
struct Register {
    address: bool,
    number: u16,
}

impl From<GeneralRegister> for Register {
    fn from(register: GeneralRegister) -> Self {
        Self {
            address: register.address,
            number: register.number.into(),
        }
    }
}

impl Display for Register {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let bank = if self.address { 'a' } else { 'd' };
        write!(out, "{bank}{}", self.number)
    }
}

fn data(number: u16) -> Register {
    Register {
        address: false,
        number,
    }
}

fn addr(number: u16) -> Register {
    Register {
        address: true,
        number,
    }
}

fn sized(name: &str, size: Size, args: impl Display) -> String {
    let suffix = match size {
        Size::Byte => 'b',
        Size::Word => 'w',
        Size::Long => 'l',
    };
    format!("{name}.{suffix} {args}")
}

fn binary(name: &str, size: Size, source: impl Display, dest: impl Display) -> String {
    sized(name, size, format_args!("{source},{dest}"))
}

fn target(base: u32, displacement: i32) -> u32 {
    base.wrapping_add_signed(displacement) & 0x00ff_ffff
}

fn index_text(index: Index) -> String {
    let register = Register {
        address: index.address,
        number: index.register.into(),
    };
    let size = if index.long { 'l' } else { 'w' };
    if index.scale == 0 {
        format!("{register}.{size}")
    } else {
        format!("{register}.{size}*{}", 1 << index.scale)
    }
}

impl Input<'_> {
    fn word(&mut self) -> Result<u16> {
        let pair = self
            .bytes
            .get(self.pos..self.pos + 2)
            .ok_or(DecodeError::Short)?;
        self.pos += 2;
        Ok(u16::from_be_bytes([pair[0], pair[1]]))
    }

    fn long(&mut self) -> Result<u32> {
        Ok((u32::from(self.word()?) << 16) | u32::from(self.word()?))
    }

    fn signed_word(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.word()?.to_be_bytes()))
    }

    fn signed_long(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.long()?.to_be_bytes()))
    }

    fn position(&self) -> Result<u32> {
        let offset = u32::try_from(self.pos).map_err(|_| DecodeError::Short)?;
        Ok(self.address.wrapping_add(offset))
    }

    fn immediate(&mut self, size: Size) -> Result<String> {
        Ok(match size {
            // A byte immediate occupies one word. Display its low byte.
            Size::Byte => format!("#${:02x}", self.word()? & 0xff),
            Size::Word => format!("#${:04x}", self.word()?),
            Size::Long => format!("#${:08x}", self.long()?),
        })
    }

    fn displacement(&mut self, size: Displacement) -> Result<i32> {
        match size {
            Displacement::Null => Ok(0),
            Displacement::Word => Ok(self.signed_word()?.into()),
            Displacement::Long => self.signed_long(),
        }
    }

    fn indexed(&mut self, register: Option<u8>) -> Result<String> {
        let pc = self.position()?;
        let base = register.map_or_else(|| "pc".into(), |reg| format!("a{reg}"));
        let extension = Extension::decode(self.word()?).ok_or(DecodeError::Reserved)?;
        let Extension::Full {
            index,
            base_suppressed,
            base_displacement,
            indirect,
        } = extension
        else {
            let Extension::Brief {
                index,
                displacement,
            } = extension
            else {
                return Err(DecodeError::Reserved);
            };
            let displacement = if register.is_some() {
                format!("{displacement}")
            } else {
                format!("${:06x}", target(pc, displacement.into()))
            };
            return Ok(format!("({displacement},{base},{})", index_text(index)));
        };

        let displacement = self.displacement(base_displacement)?;
        let mut inner = Vec::new();
        if register.is_none() && !base_suppressed {
            inner.push(format!("${:06x}", target(pc, displacement)));
        } else if base_displacement != Displacement::Null {
            inner.push(displacement_text(displacement, base_displacement));
        }
        if !base_suppressed {
            inner.push(base);
        } else if register.is_none() {
            inner.push("zpc".into());
        }
        let mut index = index.map(index_text);
        if !matches!(indirect, Indirect::PostIndexed(_)) {
            inner.extend(index.take());
        }
        if inner.is_empty() {
            inner.push("0".into());
        }
        let inner = inner.join(",");
        let outer = match indirect {
            Indirect::None => return Ok(format!("({inner})")),
            Indirect::PreIndexed(size)
            | Indirect::PostIndexed(size)
            | Indirect::Unindexed(size) => size,
        };
        let mut operands = Vec::new();
        operands.push(format!("[{inner}]"));
        operands.extend(index);
        if outer != Displacement::Null {
            operands.push(displacement_text(self.displacement(outer)?, outer));
        }
        Ok(format!("({})", operands.join(",")))
    }

    fn ea(&mut self, mode: Mode, size: Size) -> Result<String> {
        Ok(match mode {
            Mode::DataRegister(reg) => format!("d{reg}"),
            Mode::AddressRegister(reg) => format!("a{reg}"),
            Mode::Indirect(reg) => format!("(a{reg})"),
            Mode::PostIncrement(reg) => format!("(a{reg})+"),
            Mode::PreDecrement(reg) => format!("-(a{reg})"),
            Mode::Displacement(reg) => format!("({},a{reg})", self.signed_word()?),
            Mode::Indexed(reg) => self.indexed(Some(reg))?,
            Mode::AbsoluteShort => format!("${:04x}.w", self.word()?),
            Mode::AbsoluteLong => format!("${:08x}.l", self.long()?),
            Mode::PcDisplacement => {
                let base = self.position()?;
                format!("(${:06x},pc)", target(base, self.signed_word()?.into()))
            }
            Mode::PcIndexed => self.indexed(None)?,
            Mode::Immediate => self.immediate(size)?,
        })
    }

    fn operand(&mut self, op: u16, size: Size) -> Result<String> {
        self.ea(Mode::decode(op).ok_or(DecodeError::Reserved)?, size)
    }

    #[allow(clippy::too_many_lines)] // One exhaustive match on the shared opcode decoder.
    fn instruction(&mut self, op: u16, family: Mnemonic) -> Result<String> {
        use Size::{Byte, Long, Word};

        let reg = op & 7;
        let dest = (op >> 9) & 7;
        let direction = op & 0x0100 != 0;
        let normal_size = || Size::from_field(op >> 6).ok_or(DecodeError::Reserved);
        let name = || format!("{family:?}").to_ascii_lowercase();
        let [_, low] = op.to_be_bytes();
        Ok(match family {
            Mnemonic::Undefined | Mnemonic::LineA | Mnemonic::LineF => {
                return Err(DecodeError::Reserved);
            }
            Mnemonic::Illegal
            | Mnemonic::Reset
            | Mnemonic::Nop
            | Mnemonic::Rte
            | Mnemonic::Rts
            | Mnemonic::Trapv
            | Mnemonic::Rtr => name(),
            Mnemonic::Ori
            | Mnemonic::Andi
            | Mnemonic::Eori
            | Mnemonic::Subi
            | Mnemonic::Addi
            | Mnemonic::Cmpi => {
                let size = normal_size()?;
                binary(
                    &name(),
                    size,
                    self.immediate(size)?,
                    self.operand(op, size)?,
                )
            }
            Mnemonic::OriToCcr
            | Mnemonic::OriToSr
            | Mnemonic::AndiToCcr
            | Mnemonic::AndiToSr
            | Mnemonic::EoriToCcr
            | Mnemonic::EoriToSr => {
                let name = match family {
                    Mnemonic::OriToCcr | Mnemonic::OriToSr => "ori",
                    Mnemonic::AndiToCcr | Mnemonic::AndiToSr => "andi",
                    _ => "eori",
                };
                let (size, dest) = if op & 0x0040 == 0 {
                    (Byte, "ccr")
                } else {
                    (Word, "sr")
                };
                binary(name, size, self.immediate(size)?, dest)
            }
            Mnemonic::Btst | Mnemonic::Bchg | Mnemonic::Bclr | Mnemonic::Bset => {
                let size = if op & 0x0038 == 0 { Long } else { Byte };
                let bit = if direction {
                    format!("d{dest}")
                } else {
                    self.immediate(Byte)?
                };
                binary(&name(), size, bit, self.operand(op, size)?)
            }
            Mnemonic::Movep => {
                let size = if op & 0x0040 == 0 { Word } else { Long };
                let memory = format!("({},a{reg})", self.signed_word()?);
                if op & 0x0080 == 0 {
                    binary("movep", size, memory, data(dest))
                } else {
                    binary("movep", size, data(dest), memory)
                }
            }
            Mnemonic::Move | Mnemonic::Movea => {
                let size = Size::from_move_field(op >> 12).ok_or(DecodeError::Reserved)?;
                let dest = move_destination(op).ok_or(DecodeError::Reserved)?;
                binary(&name(), size, self.operand(op, size)?, self.ea(dest, size)?)
            }
            Mnemonic::Negx | Mnemonic::Clr | Mnemonic::Neg | Mnemonic::Not | Mnemonic::Tst => {
                let size = normal_size()?;
                sized(&name(), size, self.operand(op, size)?)
            }
            Mnemonic::MoveFromSr
            | Mnemonic::MoveFromCcr
            | Mnemonic::MoveToSr
            | Mnemonic::MoveToCcr => {
                let special = if matches!(family, Mnemonic::MoveFromCcr | Mnemonic::MoveToCcr) {
                    "ccr"
                } else {
                    "sr"
                };
                let operand = self.operand(op, Word)?;
                if matches!(family, Mnemonic::MoveFromSr | Mnemonic::MoveFromCcr) {
                    binary("move", Word, special, operand)
                } else {
                    binary("move", Word, operand, special)
                }
            }
            Mnemonic::Nbcd | Mnemonic::Tas => format!("{} {}", name(), self.operand(op, Byte)?),
            Mnemonic::LinkLong => binary(
                "link",
                Long,
                addr(reg),
                format_args!("#{}", self.signed_long()?),
            ),
            Mnemonic::Link => binary(
                "link",
                Word,
                addr(reg),
                format_args!("#{}", self.signed_word()?),
            ),
            Mnemonic::Swap => format!("swap d{reg}"),
            Mnemonic::Bkpt => format!("bkpt #{reg}"),
            Mnemonic::Pea | Mnemonic::Jsr | Mnemonic::Jmp => {
                format!("{} {}", name(), self.operand(op, Long)?)
            }
            Mnemonic::Ext => sized("ext", if op & 0x0040 == 0 { Word } else { Long }, data(reg)),
            Mnemonic::Extb => sized("extb", Long, data(reg)),
            Mnemonic::MovemToMemory | Mnemonic::MovemToRegisters => {
                let size = if op & 0x0040 == 0 { Word } else { Long };
                let mode = Mode::decode(op).ok_or(DecodeError::Reserved)?;
                let mask = self.word()?;
                let list = register_list(if matches!(mode, Mode::PreDecrement(_)) {
                    mask.reverse_bits()
                } else {
                    mask
                });
                let memory = self.ea(mode, size)?;
                if family == Mnemonic::MovemToMemory {
                    binary("movem", size, list, memory)
                } else {
                    binary("movem", size, memory, list)
                }
            }
            Mnemonic::Trap => format!("trap #{}", op & 15),
            Mnemonic::Unlk => format!("unlk a{reg}"),
            Mnemonic::MoveUsp if op & 8 == 0 => binary("move", Long, addr(reg), "usp"),
            Mnemonic::MoveUsp => binary("move", Long, "usp", addr(reg)),
            Mnemonic::Stop => format!("stop {}", self.immediate(Word)?),
            Mnemonic::Rtd => format!("rtd #{}", self.signed_word()?),
            Mnemonic::Chk => {
                let size = if op & 0x0080 == 0 { Long } else { Word };
                binary("chk", size, self.operand(op, size)?, data(dest))
            }
            Mnemonic::Lea => format!("lea {},a{dest}", self.operand(op, Long)?),
            Mnemonic::Addq | Mnemonic::Subq => {
                let size = normal_size()?;
                let count = quick(dest);
                binary(
                    &name(),
                    size,
                    format_args!("#{count}"),
                    self.operand(op, size)?,
                )
            }
            Mnemonic::Scc
            | Mnemonic::Dbcc
            | Mnemonic::Trapcc
            | Mnemonic::Bra
            | Mnemonic::Bsr
            | Mnemonic::Bcc => self.conditional(op, family)?,
            Mnemonic::Moveq => format!("moveq #{},d{dest}", i8::from_be_bytes([low])),
            Mnemonic::Or
            | Mnemonic::Sub
            | Mnemonic::Cmp
            | Mnemonic::Eor
            | Mnemonic::And
            | Mnemonic::Add => {
                let size = normal_size()?;
                let operand = self.operand(op, size)?;
                if direction {
                    binary(&name(), size, data(dest), operand)
                } else {
                    binary(&name(), size, operand, data(dest))
                }
            }
            Mnemonic::Suba | Mnemonic::Cmpa | Mnemonic::Adda => {
                let size = if direction { Long } else { Word };
                binary(&name(), size, self.operand(op, size)?, addr(dest))
            }
            Mnemonic::Divu | Mnemonic::Divs | Mnemonic::Mulu | Mnemonic::Muls => {
                binary(&name(), Word, self.operand(op, Word)?, data(dest))
            }
            Mnemonic::Sbcd
            | Mnemonic::Abcd
            | Mnemonic::Pack
            | Mnemonic::Unpk
            | Mnemonic::Subx
            | Mnemonic::Addx => {
                let regs = if op & 8 == 0 {
                    format!("d{reg},d{dest}")
                } else {
                    format!("-(a{reg}),-(a{dest})")
                };
                match family {
                    Mnemonic::Pack | Mnemonic::Unpk => {
                        format!("{} {regs},{}", name(), self.immediate(Word)?)
                    }
                    Mnemonic::Subx | Mnemonic::Addx => sized(&name(), normal_size()?, regs),
                    _ => format!("{} {regs}", name()),
                }
            }
            Mnemonic::Cmpm => sized("cmpm", normal_size()?, format_args!("(a{reg})+,(a{dest})+")),
            Mnemonic::Exg => match (op >> 3) & 31 {
                8 => format!("exg d{dest},d{reg}"),
                9 => format!("exg a{dest},a{reg}"),
                _ => format!("exg d{dest},a{reg}"),
            },
            Mnemonic::ShiftRegister | Mnemonic::ShiftMemory => {
                let kind = if family == Mnemonic::ShiftMemory {
                    (op >> 9) & 3
                } else {
                    (op >> 3) & 3
                };
                let name = shift(kind, direction);
                if family == Mnemonic::ShiftMemory {
                    sized(name, Word, self.operand(op, Word)?)
                } else {
                    let count = if op & 0x0020 == 0 {
                        format!("#{}", quick(dest))
                    } else {
                        format!("d{dest}")
                    };
                    binary(name, normal_size()?, count, data(reg))
                }
            }
            Mnemonic::Chk2Cmp2
            | Mnemonic::Callm
            | Mnemonic::Rtm
            | Mnemonic::Cas
            | Mnemonic::Cas2
            | Mnemonic::Moves
            | Mnemonic::MulLong
            | Mnemonic::DivLong
            | Mnemonic::Movec => self.extended(op, family)?,
            Mnemonic::Bftst
            | Mnemonic::Bfextu
            | Mnemonic::Bfchg
            | Mnemonic::Bfexts
            | Mnemonic::Bfclr
            | Mnemonic::Bfffo
            | Mnemonic::Bfset
            | Mnemonic::Bfins => self.bit_field(op, family, &name())?,
        })
    }

    fn conditional(&mut self, op: u16, family: Mnemonic) -> Result<String> {
        const CONDITIONS: [&str; 16] = [
            "t", "f", "hi", "ls", "cc", "cs", "ne", "eq", "vc", "vs", "pl", "mi", "ge", "lt", "gt",
            "le",
        ];
        let condition = CONDITIONS[usize::from((op >> 8) & 15)];
        let base = self.position()?;
        Ok(match family {
            Mnemonic::Scc => format!("s{condition} {}", self.operand(op, Size::Byte)?),
            Mnemonic::Dbcc => format!(
                "db{condition} d{},${:06x}",
                op & 7,
                target(base, self.signed_word()?.into())
            ),
            Mnemonic::Trapcc => {
                let name = format!("trap{condition}");
                match op & 7 {
                    2 => sized(&name, Size::Word, self.immediate(Size::Word)?),
                    3 => sized(&name, Size::Long, self.immediate(Size::Long)?),
                    _ => name,
                }
            }
            _ => {
                let name = match family {
                    Mnemonic::Bra => "bra".into(),
                    Mnemonic::Bsr => "bsr".into(),
                    _ => format!("b{condition}"),
                };
                let (size, offset) = match op.to_be_bytes()[1] {
                    0 => (Size::Word, self.signed_word()?.into()),
                    0xff => (Size::Long, self.signed_long()?),
                    value => (Size::Byte, i8::from_be_bytes([value]).into()),
                };
                sized(&name, size, format_args!("${:06x}", target(base, offset)))
            }
        })
    }

    fn checked_word(&mut self, reserved_mask: u16) -> Result<u16> {
        let word = self.word()?;
        if word & reserved_mask == 0 {
            Ok(word)
        } else {
            Err(DecodeError::Reserved)
        }
    }

    fn extended(&mut self, op: u16, family: Mnemonic) -> Result<String> {
        use Size::Long;
        Ok(match family {
            Mnemonic::Rtm => {
                let register = Register {
                    address: op & 8 != 0,
                    number: op & 7,
                };
                format!("rtm {register}")
            }
            Mnemonic::Callm => {
                let count = module_arguments(self.checked_word(0xff00)?);
                format!("callm #{count},{}", self.operand(op, Long)?)
            }
            Mnemonic::Chk2Cmp2 => {
                let check = BoundsCheck::from_word(self.checked_word(0x07ff)?);
                let name = if check.trap { "chk2" } else { "cmp2" };
                let size = Size::from_field(op >> 9).ok_or(DecodeError::Reserved)?;
                binary(
                    name,
                    size,
                    self.operand(op, size)?,
                    Register::from(check.register),
                )
            }
            Mnemonic::Cas => {
                let swap = CompareAndSwap::from_word(self.checked_word(0xfe38)?);
                let size = cas_size(op);
                sized(
                    "cas",
                    size,
                    format_args!(
                        "d{},d{},{}",
                        swap.compare,
                        swap.update,
                        self.operand(op, size)?
                    ),
                )
            }
            Mnemonic::Cas2 => {
                let first = self.checked_word(0x0e38)?;
                let second = self.checked_word(0x0e38)?;
                let left = CompareAndSwap::from_word(first);
                let right = CompareAndSwap::from_word(second);
                let base1 = Register::from(GeneralRegister::from_word(first));
                let base2 = Register::from(GeneralRegister::from_word(second));
                sized(
                    "cas2",
                    cas_size(op),
                    format_args!(
                        "d{}:d{},d{}:d{},({base1}):({base2})",
                        left.compare, right.compare, left.update, right.update
                    ),
                )
            }
            Mnemonic::Moves => {
                let movement = AlternateMove::from_word(self.checked_word(0x07ff)?);
                let size = Size::from_field(op >> 6).ok_or(DecodeError::Reserved)?;
                let address = self.operand(op, size)?;
                let register = Register::from(movement.register);
                if movement.to_memory {
                    binary("moves", size, register, address)
                } else {
                    binary("moves", size, address, register)
                }
            }
            Mnemonic::Movec => {
                let movement = ControlMove::from_word(self.word()?).ok_or(DecodeError::Reserved)?;
                let name = match movement.control {
                    ControlRegister::Sfc => "sfc",
                    ControlRegister::Dfc => "dfc",
                    ControlRegister::Cacr => "cacr",
                    ControlRegister::Usp => "usp",
                    ControlRegister::Vbr => "vbr",
                    ControlRegister::Caar => "caar",
                    ControlRegister::Msp => "msp",
                    ControlRegister::Isp => "isp",
                };
                let register = Register::from(movement.register);
                if op & 1 == 0 {
                    format!("movec {name},{register}")
                } else {
                    format!("movec {register},{name}")
                }
            }
            Mnemonic::MulLong | Mnemonic::DivLong => {
                self.long_arithmetic(op, family == Mnemonic::DivLong)?
            }
            _ => return Err(DecodeError::Reserved),
        })
    }

    fn long_arithmetic(&mut self, op: u16, divide: bool) -> Result<String> {
        let arithmetic = LongArithmetic::from_word(self.checked_word(0x83f8)?);
        let pair = arithmetic.wide || (divide && arithmetic.high != arithmetic.low);
        let name = match (divide, arithmetic.signed, pair && !arithmetic.wide) {
            (false, false, _) => "mulu",
            (false, true, _) => "muls",
            (true, false, false) => "divu",
            (true, true, false) => "divs",
            (true, false, true) => "divul",
            (true, true, true) => "divsl",
        };
        let low = arithmetic.low;
        let dest = if pair {
            format!("d{}:d{low}", arithmetic.high)
        } else {
            format!("d{low}")
        };
        Ok(binary(
            name,
            Size::Long,
            self.operand(op, Size::Long)?,
            dest,
        ))
    }

    fn bit_field(&mut self, op: u16, family: Mnemonic, name: &str) -> Result<String> {
        let has_register = matches!(
            family,
            Mnemonic::Bfextu | Mnemonic::Bfexts | Mnemonic::Bfffo | Mnemonic::Bfins
        );
        let word = self.checked_word(if has_register { 0x8000 } else { 0xf000 })?;
        // In the register forms, only three bits name the data register.
        if (word & 0x0800 != 0 && word & 0x0600 != 0) || (word & 0x0020 != 0 && word & 0x0018 != 0)
        {
            return Err(DecodeError::Reserved);
        }
        let bits = BitField::from_word(word);
        let operand = self.operand(op, Size::Long)?;
        let offset = field_text(bits.offset);
        let width = field_text(bits.width);
        let reg = bits.register;
        let field = format!("{operand}{{{offset}:{width}}}");
        Ok(match family {
            Mnemonic::Bfins => format!("{name} d{reg},{field}"),
            _ if has_register => format!("{name} {field},d{reg}"),
            _ => format!("{name} {field}"),
        })
    }
}

fn field_text(value: FieldValue) -> String {
    match value {
        FieldValue::Immediate(value) => format!("{value}"),
        FieldValue::Register(reg) => format!("d{reg}"),
    }
}

fn displacement_text(value: i32, size: Displacement) -> String {
    let suffix = if size == Displacement::Long { 'l' } else { 'w' };
    format!("{value}.{suffix}")
}

fn cas_size(op: u16) -> Size {
    match (op >> 9) & 3 {
        1 => Size::Byte,
        2 => Size::Word,
        _ => Size::Long,
    }
}

fn quick(field: u16) -> u16 {
    if field == 0 { 8 } else { field }
}

fn shift(kind: u16, left: bool) -> &'static str {
    match (kind, left) {
        (0, false) => "asr",
        (0, true) => "asl",
        (1, false) => "lsr",
        (1, true) => "lsl",
        (2, false) => "roxr",
        (2, true) => "roxl",
        (_, false) => "ror",
        (_, true) => "rol",
    }
}

fn register_list(mask: u16) -> String {
    let mut groups = Vec::new();
    for (bank, bits) in [('d', mask & 0xff), ('a', mask >> 8)] {
        let mut next = 0;
        while next < 8 {
            if bits & (1 << next) == 0 {
                next += 1;
                continue;
            }
            let start = next;
            next += 1;
            while next < 8 && bits & (1 << next) != 0 {
                next += 1;
            }
            if next == start + 1 {
                groups.push(format!("{bank}{start}"));
            } else {
                groups.push(format!("{bank}{start}-{bank}{}", next - 1));
            }
        }
    }
    if groups.is_empty() {
        "#0".into()
    } else {
        groups.join("/")
    }
}

#[cfg(test)]
mod tests;

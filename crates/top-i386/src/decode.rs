// SPDX-License-Identifier: MPL-2.0
//! Instruction decoder: prefixes, opcode, `ModRM`, SIB, displacement and
//! immediates \[1, sections 17.1 and 17.2]. It reads no register, so the
//! interpreter, the disassembler and a predecoder can share it.

use top_x86::{Base16, Disp16, Ea16, Index16, ea16};

use crate::regs::{Seg, gpr};
use crate::table::{Form, Map, field_defined, form, lockable, memory_only};

/// Longest instruction, prefixes included. A longer one raises a general
/// protection fault \[1, section 9.8.13].
pub const MAX_LENGTH: u8 = 15;

/// Where instruction bytes come from.
pub trait Source {
    /// Why a byte could not be read: a limit or page fault.
    type Fault;

    /// The next byte.
    ///
    /// # Errors
    ///
    /// The fault that the fetch raised.
    fn next(&mut self) -> Result<u8, Self::Fault>;

    /// The bytes since the last call are a component: a prefix, an opcode,
    /// `ModRM` or `SIB` byte, a displacement or an immediate. The decoder takes a
    /// clock for each.
    fn component(&mut self) {}
}

/// Why decoding stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop<F> {
    /// Undefined opcode, exception 6.
    Undefined,
    /// More than [`MAX_LENGTH`] bytes, exception 13 with error code 0.
    TooLong,
    /// The byte source faulted.
    Fetch(F),
}

/// Repeat prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    /// `F2h`: repeat while not equal.
    NotEqual,
    /// `F3h`: repeat, or repeat while equal.
    Equal,
}

/// Prefixes in effect. A later prefix of the same group replaces an earlier
/// one, which is `inferred`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefixes {
    /// Segment override.
    pub segment: Option<Seg>,
    /// Repeat prefix.
    pub repeat: Option<Repeat>,
    /// `LOCK`.
    pub lock: bool,
    /// `66h`.
    pub operand: bool,
    /// `67h`.
    pub address: bool,
}

/// Address of a memory operand, before any register is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    /// Base register, an index of [`gpr`].
    pub base: Option<u8>,
    /// Index register.
    pub index: Option<u8>,
    /// Left shift, 0-3, of the index, or of the base when there is no index.
    /// The data sheet calls the second case undefined \[2]; it is what a
    /// 386EX does \[3].
    pub scale: u8,
    /// Displacement, sign-extended to 32 bits.
    pub displacement: u32,
    /// Segment, after a possible override.
    pub segment: Seg,
    /// 32-bit addressing. Otherwise the sum is cut to 16 bits.
    pub wide: bool,
}

impl Address {
    /// Two registers in an address take one more clock (rule 1 of
    /// [`crate::timing`]).
    #[must_use]
    pub const fn two_registers(&self) -> bool {
        self.base.is_some() && self.index.is_some()
    }

    /// Offset inside the segment.
    #[must_use]
    pub const fn offset(&self, registers: &[u32; 8]) -> u32 {
        let mut sum = self.displacement;
        let (plain, scaled) = match self.index {
            Some(_) => (self.base, self.index),
            None => (None, self.base),
        };
        if let Some(base) = plain {
            sum = sum.wrapping_add(registers[(base & 7) as usize]);
        }
        if let Some(index) = scaled {
            sum = sum.wrapping_add(registers[(index & 7) as usize] << self.scale);
        }
        if self.wide { sum } else { sum & 0xffff }
    }
}

/// What the mode and `r/m` fields name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A register, by its field.
    Register(u8),
    /// Memory.
    Memory(Address),
}

/// Decoded `ModRM` byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModRm {
    /// Register field, or the operation inside a group.
    pub field: u8,
    /// The other operand.
    pub place: Place,
}

/// A decoded instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    /// Prefixes.
    pub prefixes: Prefixes,
    /// Opcode map.
    pub map: Map,
    /// Opcode byte in that map.
    pub opcode: u8,
    /// Operand size of the forms that are not byte operations: 32 bits when
    /// set, else 16.
    pub operand32: bool,
    /// Address size: 32 bits when set, else 16.
    pub address32: bool,
    /// Operands of the forms with a `ModRM` byte.
    pub modrm: Option<ModRm>,
    /// First immediate. Byte immediates are zero-extended; the
    /// displacements of short jumps are sign-extended.
    pub immediate: u32,
    /// Second immediate: selector of a far pointer, level of `ENTER`.
    pub second: u16,
    /// Bytes used, 1 to [`MAX_LENGTH`].
    pub length: u8,
}

impl Instruction {
    /// Stands for the work that no instruction causes.
    pub(crate) const NONE: Self = Self {
        prefixes: Prefixes {
            segment: None,
            repeat: None,
            lock: false,
            operand: false,
            address: false,
        },
        map: Map::One,
        opcode: 0,
        operand32: false,
        address32: false,
        modrm: None,
        immediate: 0,
        second: 0,
        length: 0,
    };
}

struct Reader<'a, S: Source> {
    source: &'a mut S,
    length: u8,
}

impl<S: Source> Reader<'_, S> {
    /// A byte that is a component.
    fn part(&mut self) -> Result<u8, Stop<S::Fault>> {
        let byte = self.byte()?;
        self.source.component();
        Ok(byte)
    }

    fn byte(&mut self) -> Result<u8, Stop<S::Fault>> {
        if self.length == MAX_LENGTH {
            return Err(Stop::TooLong);
        }
        let byte = self.source.next().map_err(Stop::Fetch)?;
        self.length += 1;
        Ok(byte)
    }

    fn signed(&mut self) -> Result<u32, Stop<S::Fault>> {
        Ok(self.byte()? as i8 as u32)
    }

    fn word(&mut self) -> Result<u16, Stop<S::Fault>> {
        Ok(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }

    fn sized(&mut self, wide: bool) -> Result<u32, Stop<S::Fault>> {
        let low = u32::from(self.word()?);
        if wide {
            Ok(low | u32::from(self.word()?) << 16)
        } else {
            Ok(low)
        }
    }

    /// 16-bit address forms, from the shared library.
    fn address16(&mut self, form: Ea16) -> Result<Address, Stop<S::Fault>> {
        let displacement = match form.disp {
            Disp16::None => 0,
            Disp16::Byte => self.signed()?,
            Disp16::Word => u32::from(self.word()?),
        };
        if form.disp != Disp16::None {
            self.source.component();
        }
        Ok(Address {
            base: match form.base {
                Base16::None => None,
                Base16::Bx => Some(gpr::EBX as u8),
                Base16::Bp => Some(gpr::EBP as u8),
            },
            index: match form.index {
                Index16::None => None,
                Index16::Si => Some(gpr::ESI as u8),
                Index16::Di => Some(gpr::EDI as u8),
            },
            scale: 0,
            displacement,
            segment: if form.stack { Seg::Ss } else { Seg::Ds },
            wide: false,
        })
    }

    /// 32-bit address forms \[1, tables 17-3 and 17-4].
    fn address32(&mut self, mode: u8, rm: u8) -> Result<Address, Stop<S::Fault>> {
        const ESP: u8 = gpr::ESP as u8;
        const EBP: u8 = gpr::EBP as u8;
        let (mut base, mut index, mut scale) = (Some(rm), None, 0);
        if rm == ESP {
            let sib = self.part()?;
            base = Some(sib & 7);
            scale = sib >> 6;
            let field = (sib >> 3) & 7;
            if field != ESP {
                index = Some(field);
            }
        }
        // Without a displacement, EBP as a base means "displacement only".
        let absolute = mode == 0 && base == Some(EBP);
        if absolute {
            base = None;
        }
        let displacement = match mode {
            0 if absolute => self.sized(true)?,
            0 => 0,
            1 => self.signed()?,
            _ => self.sized(true)?,
        };
        if mode != 0 || absolute {
            self.source.component();
        }
        Ok(Address {
            base,
            index,
            scale,
            displacement,
            segment: match base {
                Some(ESP | EBP) => Seg::Ss,
                _ => Seg::Ds,
            },
            wide: true,
        })
    }
}

/// Decode one instruction. `big` is the D bit of the code segment: it gives
/// the default operand and address size.
///
/// An undefined opcode is reported as soon as the bytes that identify it are
/// read, so a fetch fault in a later byte does not hide it. Which of the two
/// the processor reports is not documented (U-4720).
///
/// # Errors
///
/// [`Stop`]; the caller raises the exception at the start of the instruction.
pub fn decode<S: Source>(source: &mut S, big: bool) -> Result<Instruction, Stop<S::Fault>> {
    let mut reader = Reader { source, length: 0 };
    let mut prefixes = Prefixes::default();
    let mut opcode = reader.part()?;
    while form(Map::One, opcode) == Form::Prefix {
        match opcode {
            0x26 => prefixes.segment = Some(Seg::Es),
            0x2e => prefixes.segment = Some(Seg::Cs),
            0x36 => prefixes.segment = Some(Seg::Ss),
            0x3e => prefixes.segment = Some(Seg::Ds),
            0x64 => prefixes.segment = Some(Seg::Fs),
            0x65 => prefixes.segment = Some(Seg::Gs),
            0x66 => prefixes.operand = true,
            0x67 => prefixes.address = true,
            0xf0 => prefixes.lock = true,
            0xf2 => prefixes.repeat = Some(Repeat::NotEqual),
            _ => prefixes.repeat = Some(Repeat::Equal),
        }
        opcode = reader.part()?;
    }
    let mut map = Map::One;
    if form(map, opcode) == Form::Escape {
        map = Map::Two;
        opcode = reader.part()?;
    }
    let operand32 = big != prefixes.operand;
    let address32 = big != prefixes.address;
    let form = form(map, opcode);
    if form == Form::Undefined {
        return Err(Stop::Undefined);
    }

    let has_modrm = matches!(
        form,
        Form::ModRm
            | Form::Registers
            | Form::ModRmImm8
            | Form::ModRmImmZ
            | Form::TestImm8
            | Form::TestImmZ
    );
    // An opcode that no field makes lockable is refused before its `ModRM`.
    if prefixes.lock && !(0..8).any(|field| lockable(map, opcode, field)) {
        return Err(Stop::Undefined);
    }
    let modrm_byte = if has_modrm {
        Some(reader.part()?)
    } else {
        None
    };
    // The opcode, the field and the mode decide whether the instruction exists.
    let (field, in_memory) = match modrm_byte {
        Some(byte) => ((byte >> 3) & 7, form != Form::Registers && byte < 0xc0),
        None => (0, false),
    };
    if !field_defined(map, opcode, field)
        || (has_modrm && !in_memory && memory_only(map, opcode, field))
        || (prefixes.lock && !(in_memory && lockable(map, opcode, field)))
    {
        return Err(Stop::Undefined);
    }
    let modrm = match modrm_byte {
        Some(byte) if in_memory => {
            let mut address = match ea16(byte) {
                Some(form) if !address32 => reader.address16(form)?,
                _ => reader.address32(byte >> 6, byte & 7)?,
            };
            if let Some(segment) = prefixes.segment {
                address.segment = segment;
            }
            Some(ModRm {
                field,
                place: Place::Memory(address),
            })
        }
        Some(byte) => Some(ModRm {
            field,
            place: Place::Register(byte & 7),
        }),
        None => None,
    };

    let before = reader.length;
    let test = field < 2;
    let mut second = 0;
    let immediate = match form {
        Form::ModRmImm8 | Form::Imm8 => u32::from(reader.byte()?),
        Form::TestImm8 if test => u32::from(reader.byte()?),
        Form::ModRmImmZ | Form::ImmZ | Form::RelZ => reader.sized(operand32)?,
        Form::TestImmZ if test => reader.sized(operand32)?,
        Form::Imm16 => u32::from(reader.word()?),
        Form::Offset => reader.sized(address32)?,
        Form::Rel8 => reader.signed()?,
        Form::Enter => {
            // The data sheet calls the frame size a displacement.
            let frame = reader.word()?;
            reader.source.component();
            second = u16::from(reader.byte()?);
            u32::from(frame)
        }
        Form::Far => {
            let offset = reader.sized(operand32)?;
            second = reader.word()?;
            offset
        }
        _ => 0,
    };
    if reader.length != before {
        reader.source.component();
    }
    Ok(Instruction {
        prefixes,
        map,
        opcode,
        operand32,
        address32,
        modrm,
        immediate,
        second,
        length: reader.length,
    })
}

#[cfg(test)]
mod lengths;

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes that are left, and the components so far.
    struct Bytes<'a>(&'a [u8], u8);

    impl Source for Bytes<'_> {
        type Fault = ();

        fn next(&mut self) -> Result<u8, ()> {
            let (first, rest) = self.0.split_first().ok_or(())?;
            self.0 = rest;
            Ok(*first)
        }

        fn component(&mut self) {
            self.1 += 1;
        }
    }

    pub(super) fn run(bytes: &[u8], big: bool) -> Result<Instruction, Stop<()>> {
        let mut source = Bytes(bytes, 0);
        let result = decode(&mut source, big);
        if let Ok(instruction) = &result {
            assert_eq!(
                usize::from(instruction.length) + source.0.len(),
                bytes.len()
            );
        }
        result
    }

    fn address(bytes: &[u8], big: bool) -> Address {
        match run(bytes, big).unwrap().modrm.unwrap().place {
            Place::Memory(address) => address,
            Place::Register(_) => panic!("register operand"),
        }
    }

    #[test]
    fn prefixes_flip_the_default_sizes() {
        let i = run(&[0x66, 0xb8, 1, 2, 3, 4], false).unwrap();
        assert_eq!((i.immediate, i.length), (0x0403_0201, 6));
        let i = run(&[0x66, 0xb8, 1, 2], true).unwrap();
        assert_eq!((i.immediate, i.length), (0x0201, 4));
        let i = run(&[0x67, 0xa0, 1, 2], true).unwrap();
        assert_eq!((i.immediate, i.address32), (0x0201, false));
    }

    #[test]
    fn whole_displacements_and_immediates_are_one_component() {
        for (code, big, components) in [
            (&[0x90][..], false, 1),
            (&[0x0f, 0xb6, 0xc3], false, 3),
            // ADD word ES:[100h], 1234h
            (&[0x26, 0x81, 0x06, 0, 1, 0x34, 0x12], false, 5),
            // MOV EAX, [ESP], [ESP+4] and [disp32]
            (&[0x8b, 0x04, 0x24], true, 3),
            (&[0x8b, 0x44, 0x24, 4], true, 4),
            (&[0x8b, 0x05, 0, 0, 0, 0], true, 3),
            // MOV AL, [offset]; CALL far; ENTER
            (&[0xa0, 0, 0], false, 2),
            (&[0x9a, 0, 0, 0, 0], false, 2),
            (&[0xc8, 0, 0, 1], false, 3),
        ] {
            let mut source = Bytes(code, 0);
            decode(&mut source, big).unwrap();
            assert_eq!(source.1, components);
        }
    }

    #[test]
    fn sixteen_bit_addresses() {
        let regs = [0, 0, 0, 0x1_0010, 0, 0x20, 0xffff, 0];
        // [BX+SI-1]
        let a = address(&[0x8b, 0x40, 0xff], false);
        assert_eq!((a.offset(&regs), a.segment), (0x000e, Seg::Ds));
        // [BP+2]
        let a = address(&[0x8b, 0x46, 0x02], false);
        assert_eq!((a.offset(&regs), a.segment), (0x22, Seg::Ss));
        // [1234h]
        let a = address(&[0x8b, 0x06, 0x34, 0x12], false);
        assert_eq!((a.offset(&regs), a.segment), (0x1234, Seg::Ds));
    }

    #[test]
    fn scaled_index_addresses() {
        let regs = [1, 0x10, 0, 0, 0x1000, 0x2000, 0, 0];
        // [EAX+ECX*4]
        let a = address(&[0x8b, 0x04, 0x88], true);
        assert_eq!((a.offset(&regs), a.segment), (0x41, Seg::Ds));
        // [ESP+8]
        let a = address(&[0x8b, 0x44, 0x24, 0x08], true);
        assert_eq!((a.offset(&regs), a.segment), (0x1008, Seg::Ss));
        // [ECX*2+disp32], no base
        let a = address(&[0x8b, 0x04, 0x4d, 0, 1, 0, 0], true);
        assert_eq!((a.offset(&regs), a.segment), (0x120, Seg::Ds));
        // No index and a scale: the base is scaled.
        let a = address(&[0x8b, 0x04, 0x61], true);
        assert_eq!((a.offset(&regs), a.segment), (0x20, Seg::Ds));
        // [disp32] with an override
        let a = address(&[0x65, 0x8b, 0x05, 4, 0, 0, 0], true);
        assert_eq!((a.offset(&regs), a.segment), (4, Seg::Gs));
    }

    #[test]
    fn group_three_has_an_immediate_for_test_only() {
        assert_eq!(run(&[0xf7, 0xc0, 1, 2], false).unwrap().length, 4);
        assert_eq!(run(&[0xf7, 0xd0], false).unwrap().length, 2);
        assert_eq!(run(&[0xf6, 0xc8, 0], false).unwrap().length, 3);
    }

    #[test]
    fn far_pointer_and_enter() {
        let i = run(&[0xea, 1, 0, 0, 0, 8, 0], true).unwrap();
        assert_eq!((i.immediate, i.second), (1, 8));
        let i = run(&[0xc8, 0x10, 0, 3], true).unwrap();
        assert_eq!((i.immediate, i.second), (0x10, 3));
    }

    #[test]
    fn undefined_encodings() {
        for bytes in [
            &[0x0f, 0x0b][..],
            &[0x8d, 0xc0],
            &[0x8e, 0xc8],
            &[0xf0, 0x90],
            &[0xf0, 0x01, 0xc0],
            &[0x0f, 0x20, 0xc8],
            &[0xf0, 0x0f, 0xa3, 0x08],
            // The field is enough: the address bytes are missing.
            &[0xc7, 0x8e],
            &[0xf0, 0x81, 0xbe],
            &[0xf0, 0x8b],
        ] {
            assert_eq!(run(bytes, false), Err(Stop::Undefined));
        }
        assert!(run(&[0xf0, 0x01, 0x00], false).is_ok());
    }

    #[test]
    fn length_limit() {
        let mut bytes = [0x66; 16];
        bytes[14] = 0x90;
        assert_eq!(run(&bytes[..15], false).unwrap().length, 15);
        bytes[14] = 0x66;
        bytes[15] = 0x90;
        assert_eq!(run(&bytes, false), Err(Stop::TooLong));
    }
}

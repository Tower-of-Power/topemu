// SPDX-License-Identifier: MPL-2.0
//! Decode a snapshot of instruction bytes, without touching a live bus.
use crate::flow::{AccessRole, EffectiveAddress, InstructionFacts, Operand, Width};
use crate::symbols::Symbols;
pub use crate::v810;
pub mod pce;
pub mod pcfx;
pub mod sh2;
pub mod ssp1601;
use alloc::{format, string::String};
use core::fmt;

mod m68k;
pub use m68k::m68k_bytes;
mod z80;
use m68k::M68kForm;
pub(crate) use m68k::is_displacement;
pub use z80::read_instruction as read_z80_instruction;
use z80::{Space, ZForm};
include!(concat!(env!("OUT_DIR"), "/listing.rs"));

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Cpu {
    M68k,
    Z80,
    M65sc02,
}
impl Cpu {
    /// Mask of addresses representable on this CPU's logical bus.
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::M68k => 0xff_ffff,
            Self::Z80 | Self::M65sc02 => 0xffff,
        }
    }
}
impl fmt::Display for Cpu {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::M68k => "m68k",
            Self::Z80 => "z80",
            Self::M65sc02 => "65sc02",
        })
    }
}

/// One decoded location. The exact encoding distinguishes aliases and ignored prefixes.
#[derive(Debug, PartialEq, Eq)]
pub struct ListingRow<'a> {
    pub cpu: Cpu,
    pub pc: u32,
    pub bytes: &'a [u8],
    /// Key in the CPU's spec extract (terminal form for a prefixed Z80 instruction).
    pub form: &'static str,
    pub instruction: String,
    /// Static target (base before indexing for a PC-indexed operand).
    pub relative_target: Option<u32>,
}

impl ListingRow<'_> {
    #[must_use]
    pub fn render(&self, symbols: &Symbols) -> String {
        use core::fmt::Write;
        let width = if self.cpu == Cpu::M68k { 6 } else { 4 };
        let mut line = format!("{} {:0width$X}", self.cpu, self.pc);
        if let Some((name, offset)) = symbols.resolve(self.cpu, self.pc) {
            write!(line, " {name}").unwrap();
            if offset != 0 {
                write!(line, "+${offset:X}").unwrap();
            }
        }
        line.push_str("  ");
        for byte in self.bytes {
            write!(line, "{byte:02X} ").unwrap();
        }
        write!(line, " {}", self.instruction).unwrap();
        if let Some((name, offset)) = self
            .relative_target
            .and_then(|pc| symbols.resolve(self.cpu, pc))
        {
            write!(line, " <{name}").unwrap();
            if offset != 0 {
                write!(line, "+${offset:X}").unwrap();
            }
            line.push('>');
        }
        line
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    pc: u32,
    target: Option<u32>,
}
impl<'a> Cursor<'a> {
    fn new(pc: u32, bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            pc,
            target: None,
        }
    }

    fn address(&self, cpu: Cpu) -> u32 {
        let offset = u32::try_from(self.pos & 0xff_ffff).unwrap();
        self.pc.wrapping_add(offset) & cpu.mask()
    }

    fn relative(&mut self, base: u32, offset: i32, mask: u32) -> u32 {
        let target = base.wrapping_add_signed(offset) & mask;
        self.target = Some(target);
        target
    }
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }
    fn signed_word(&mut self) -> Option<i16> {
        Some(i16::from_be_bytes([self.byte()?, self.byte()?]))
    }
    fn word(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes([self.byte()?, self.byte()?]))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unresolved {
    Truncated,
    UnsupportedCpu,
}

#[derive(Default)]
struct Operands(alloc::vec::Vec<Operand>);

impl Operands {
    fn add(&mut self, ea: EffectiveAddress, width: Width, role: AccessRole) {
        self.0.push(Operand { ea, width, role });
    }
}

/// Decode static facts without rendering or consulting a live machine.
///
/// # Errors
/// A missing opcode, prefix terminator or extension leaves the entire
/// instruction unresolved. Only the 68000 and Z80 have structured decoders.
pub fn decode_facts(cpu: Cpu, pc: u32, bytes: &[u8]) -> Result<InstructionFacts, Unresolved> {
    let mut cursor = Cursor::new(pc & cpu.mask(), bytes);
    let mut operands = Operands::default();
    let control = match cpu {
        Cpu::M68k => m68k::facts(&mut cursor, &mut operands),
        Cpu::Z80 => z80::facts(&mut cursor, &mut operands),
        Cpu::M65sc02 => return Err(Unresolved::UnsupportedCpu),
    }
    .ok_or(Unresolved::Truncated)?;
    Ok(InstructionFacts {
        byte_len: cursor.pos,
        next_pc: cursor.address(cpu),
        control,
        operands: operands.0,
    })
}

/// Decode the first complete instruction. Returns `None` if more bytes are needed.
/// The PC and branch targets wrap in the specified CPU's address space.
#[must_use]
pub fn decode(cpu: Cpu, pc: u32, bytes: &[u8]) -> Option<ListingRow<'_>> {
    let mut cursor = Cursor::new(pc, bytes);
    let pc = pc & cpu.mask();
    let (form, instruction) = match cpu {
        Cpu::M68k => m68k::instruction(pc, &mut cursor)?,
        Cpu::Z80 => z80::instruction(pc, &mut cursor)?,
        Cpu::M65sc02 => {
            let row = crate::m65sc02::decode(
                u16::try_from(pc).ok()?,
                bytes,
                crate::m65sc02::Profile::LynxII,
            )?;
            cursor.pos = row.bytes.len();
            cursor.target = row.target.map(u32::from);
            (row.mnemonic, row.text)
        }
    };
    Some(ListingRow {
        cpu,
        pc,
        bytes: &bytes[..cursor.pos],
        form,
        instruction,
        relative_target: cursor.target,
    })
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MPL-2.0
//! Disassembler, driven by the decode tables.
//!
//! Scalar text follows the usual MIPS form. A vector source carries its
//! element selector in brackets: a digit for one element, a digit with `h`
//! or `q` for a selector that repeats inside each half or quarter of the
//! vector, and nothing for the whole vector. Vector moves, loads and stores
//! carry the byte number there. Branch and jump targets are addresses in
//! instruction memory.
//!
//! A word without a documented instruction prints as `.word`.

use core::fmt::{self, Display, Formatter, Write};

use crate::PC_MASK;
use crate::decode::{LoadStore, Op, VectorOp, decode, element, move_element, offset, vd, vs, vt};

/// General register names.
const NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6",
    "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp",
    "ra",
];

/// Interface registers of `mfc0` and `mtc0`: the signal processor's eight,
/// then the display processor's.
const INTERFACE: [&str; 16] = [
    "SP_MEM_ADDR",
    "SP_DRAM_ADDR",
    "SP_RD_LEN",
    "SP_WR_LEN",
    "SP_STATUS",
    "SP_DMA_FULL",
    "SP_DMA_BUSY",
    "SP_SEMAPHORE",
    "DP_START",
    "DP_END",
    "DP_CURRENT",
    "DP_STATUS",
    "DP_CLOCK",
    "DP_BUSY",
    "DP_PIPE_BUSY",
    "DP_TMEM_BUSY",
];

/// Text of each element selector.
///
/// Selector 1 is the whole vector, as 0 is; it stays visible.
const SELECTORS: [&str; 16] = [
    "", "[v]", "[0q]", "[1q]", "[0h]", "[1h]", "[2h]", "[3h]", "[0]", "[1]", "[2]", "[3]", "[4]",
    "[5]", "[6]", "[7]",
];

/// An instruction word with its address. [`Display`] writes the text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    pub word: u32,
    pub pc: u32,
}

/// Writes in lower case.
struct Lower<'a, 'b>(&'a mut Formatter<'b>);

impl Write for Lower<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for letter in text.chars() {
            self.0.write_char(letter.to_ascii_lowercase())?;
        }
        Ok(())
    }
}

/// A signed number in hexadecimal.
struct Signed(i32);

impl Display for Signed {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        write!(f, "{sign}{:#x}", self.0.unsigned_abs())
    }
}

const fn general(index: u32) -> &'static str {
    NAMES[(index & 31) as usize]
}

/// The letter of a load or store form and the unit of its offset.
const fn form(form: LoadStore) -> (char, i32) {
    match form {
        LoadStore::Byte => ('b', 1),
        LoadStore::Short => ('s', 2),
        LoadStore::Long => ('l', 4),
        LoadStore::Double => ('d', 8),
        LoadStore::Quad => ('q', 16),
        LoadStore::Rest => ('r', 16),
        LoadStore::Packed => ('p', 8),
        LoadStore::UnsignedPacked => ('u', 8),
        LoadStore::Half => ('h', 16),
        LoadStore::Fourth => ('f', 16),
        LoadStore::Wrap => ('w', 16),
        LoadStore::Transpose => ('t', 16),
    }
}

impl Instruction {
    fn immediate(self) -> i32 {
        i32::from(self.word as u16 as i16)
    }

    fn relative(self) -> u32 {
        let offset = (self.immediate() << 2) as u32;
        self.pc.wrapping_add(4).wrapping_add(offset) & PC_MASK
    }

    fn vector(self, op: VectorOp, f: &mut Formatter<'_>) -> fmt::Result {
        let word = self.word;
        let (dest, first, second) = (vd(word), vs(word), vt(word));
        match op {
            VectorOp::Rsvd => return write!(f, ".word {word:#010x}"),
            VectorOp::Vnop | VectorOp::Vnull => return write!(Lower(f), "{op:?}"),
            _ => write!(Lower(f), "{op:?} ")?,
        }
        match op {
            // The first source field names the element that is written.
            VectorOp::Vrcp
            | VectorOp::Vrcpl
            | VectorOp::Vrcph
            | VectorOp::Vmov
            | VectorOp::Vrsq
            | VectorOp::Vrsql
            | VectorOp::Vrsqh => {
                let (target, source) = (first & 7, element(word) & 7);
                write!(f, "$v{dest}[{target}], $v{second}[{source}]")
            }
            // The selector names the part of the accumulator.
            VectorOp::Vsar => {
                let part = match element(word) {
                    8 => "acc_hi",
                    9 => "acc_md",
                    10 => "acc_lo",
                    other => return write!(f, "$v{dest}, {other}"),
                };
                write!(f, "$v{dest}, {part}")
            }
            _ => {
                let selector = SELECTORS[element(word) as usize];
                write!(f, "$v{dest}, $v{first}, $v{second}{selector}")
            }
        }
    }

    fn transfer(self, prefix: char, kind: LoadStore, f: &mut Formatter<'_>) -> fmt::Result {
        let word = self.word;
        let (letter, unit) = form(kind);
        let (target, byte) = (vt(word), move_element(word));
        let base = general(word >> 21);
        let offset = Signed(offset(word) * unit);
        write!(f, "{prefix}{letter}v $v{target}[{byte}], {offset}({base})")
    }

    fn operands(self, op: Op, f: &mut Formatter<'_>) -> fmt::Result {
        let word = self.word;
        let source = general(word >> 21);
        let second = general(word >> 16);
        let dest = general(word >> 11);
        let signed = Signed(self.immediate());
        match op {
            Op::Break => match word >> 6 & 0xf_ffff {
                0 => Ok(()),
                code => write!(f, " {code:#x}"),
            },
            Op::Sll | Op::Srl | Op::Sra => {
                write!(f, " {dest}, {second}, {}", word >> 6 & 31)
            }
            Op::Sllv | Op::Srlv | Op::Srav => write!(f, " {dest}, {second}, {source}"),
            Op::Jr => write!(f, " {source}"),
            Op::Jalr if vs(word) == 31 => write!(f, " {source}"),
            Op::Jalr => write!(f, " {dest}, {source}"),
            Op::J | Op::Jal => write!(f, " {:#x}", (word << 2) & PC_MASK),
            Op::Beq | Op::Bne => write!(f, " {source}, {second}, {:#x}", self.relative()),
            Op::Blez | Op::Bgtz | Op::Bltz | Op::Bgez | Op::Bltzal | Op::Bgezal => {
                write!(f, " {source}, {:#x}", self.relative())
            }
            Op::Addi | Op::Addiu | Op::Slti | Op::Sltiu => {
                write!(f, " {second}, {source}, {signed}")
            }
            Op::Andi | Op::Ori | Op::Xori => {
                write!(f, " {second}, {source}, {:#x}", word & 0xffff)
            }
            Op::Lui => write!(f, " {second}, {:#x}", word & 0xffff),
            Op::Mfc0 | Op::Mtc0 => {
                write!(f, " {second}, {}", INTERFACE[(vs(word) & 15) as usize])
            }
            Op::Mfc2 | Op::Mtc2 => {
                write!(f, " {second}, $v{}[{}]", vs(word), move_element(word))
            }
            Op::Cfc2 | Op::Ctc2 => {
                let control = ["vco", "vcc", "vce", "vce"][(vs(word) & 3) as usize];
                write!(f, " {second}, {control}")
            }
            Op::Lb | Op::Lh | Op::Lw | Op::Lbu | Op::Lhu | Op::Lwu | Op::Sb | Op::Sh | Op::Sw => {
                write!(f, " {second}, {signed}({source})")
            }
            _ => write!(f, " {dest}, {source}, {second}"),
        }
    }
}

impl Display for Instruction {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match decode(self.word) {
            Op::Rsvd => write!(f, ".word {:#010x}", self.word),
            _ if self.word == 0 => f.write_str("nop"),
            Op::Vector(op) => self.vector(op, f),
            Op::Load(kind) => self.transfer('l', kind, f),
            Op::Store(kind) => self.transfer('s', kind, f),
            op => {
                write!(Lower(f), "{op:?}")?;
                self.operands(op, f)
            }
        }
    }
}

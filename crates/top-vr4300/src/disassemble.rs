// SPDX-License-Identifier: MPL-2.0
//! Disassembler, driven by the decode table.
//!
//! Text follows NEC's manual \[1], ch. 16 and 17, with the register names of
//! the usual MIPS calling convention. Branch and jump targets are absolute
//! addresses. Each alias stands for one encoding, so no information is lost:
//!
//! - `nop`: the all-zero word.
//! - `move rd, rs`: `or` with register 0.
//! - `li rt, n`: `addiu` from register 0.
//! - `b`, `beqz`, `bnez`, `beqzl`, `bnezl`: compares with register 0.
//!
//! A word that is not an instruction prints as `.word`.

use core::fmt::{self, Display, Formatter, Write};

use crate::{
    Format, Op, Register, decode, format, funct, immediate, opcode, rd, rs, rt, sa,
    signed_immediate, target,
};

/// General register names.
const NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6",
    "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp",
    "ra",
];

/// Compare conditions, by the low four bits of the word.
const CONDITIONS: [&str; 16] = [
    "f", "un", "eq", "ueq", "olt", "ult", "ole", "ule", "sf", "ngle", "seq", "ngl", "lt", "nge",
    "le", "ngt",
];

/// An instruction word with its address. [`Display`] writes the text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    pub word: u32,
    pub pc: u64,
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
struct Signed(i64);

impl Display for Signed {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        write!(f, "{sign}{:#x}", self.0.unsigned_abs())
    }
}

const fn general(index: u32) -> &'static str {
    NAMES[(index & 31) as usize]
}

impl Instruction {
    /// Target of a relative branch.
    fn relative(self) -> u64 {
        let offset = (signed_immediate(self.word) << 2) as u64;
        self.pc.wrapping_add(4).wrapping_add(offset)
    }

    /// Target of `J` and `JAL`.
    fn region(self) -> u64 {
        let slot = self.pc.wrapping_add(4);
        slot & !0x0fff_ffff | u64::from(target(self.word)) << 2
    }

    fn memory(self, f: &mut Formatter<'_>) -> fmt::Result {
        let base = general(rs(self.word));
        write!(f, "{}({base})", Signed(signed_immediate(self.word)))
    }

    /// The aliases of the module header.
    fn alias(self, op: Op, f: &mut Formatter<'_>) -> Option<fmt::Result> {
        let word = self.word;
        let (source, second) = (general(rs(word)), general(rt(word)));
        Some(match op {
            _ if word == 0 => f.write_str("nop"),
            Op::Or if rt(word) == 0 => write!(f, "move {}, {source}", general(rd(word))),
            Op::Addiu if rs(word) == 0 => {
                write!(f, "li {second}, {}", Signed(signed_immediate(word)))
            }
            Op::Beq if rs(word) == 0 && rt(word) == 0 => write!(f, "b {:#x}", self.relative()),
            Op::Beq | Op::Bne | Op::Beql | Op::Bnel if rt(word) == 0 => {
                let name = match op {
                    Op::Beq => "beqz",
                    Op::Bne => "bnez",
                    Op::Beql => "beqzl",
                    _ => "bnezl",
                };
                write!(f, "{name} {source}, {:#x}", self.relative())
            }
            _ => return None,
        })
    }

    /// Coprocessor 1 operations, whose names carry a format.
    fn float(self, op: Op, f: &mut Formatter<'_>) -> Option<fmt::Result> {
        let word = self.word;
        let suffix = match format(word) {
            Some(Format::Single) => "s",
            Some(Format::Double) => "d",
            Some(Format::Word) => "w",
            Some(Format::Long) => "l",
            None => return None,
        };
        let (left, right, dest) = (rd(word), rt(word), sa(word));
        let name = match op {
            Op::FAdd => "add",
            Op::FSub => "sub",
            Op::FMul => "mul",
            Op::FDiv => "div",
            Op::FSqrt => "sqrt",
            Op::FAbs => "abs",
            Op::FMov => "mov",
            Op::FNeg => "neg",
            Op::RoundL => "round.l",
            Op::TruncL => "trunc.l",
            Op::CeilL => "ceil.l",
            Op::FloorL => "floor.l",
            Op::RoundW => "round.w",
            Op::TruncW => "trunc.w",
            Op::CeilW => "ceil.w",
            Op::FloorW => "floor.w",
            Op::CvtS => "cvt.s",
            Op::CvtD => "cvt.d",
            Op::CvtW => "cvt.w",
            Op::CvtL => "cvt.l",
            Op::FCmp => {
                let condition = CONDITIONS[(funct(word) & 15) as usize];
                return Some(write!(f, "c.{condition}.{suffix} $f{left}, $f{right}"));
            }
            _ => return None,
        };
        Some(if matches!(op, Op::FAdd | Op::FSub | Op::FMul | Op::FDiv) {
            write!(f, "{name}.{suffix} $f{dest}, $f{left}, $f{right}")
        } else {
            write!(f, "{name}.{suffix} $f{dest}, $f{left}")
        })
    }

    /// Coprocessor 2 encodings; the processor has no such unit.
    fn second_unit(self, f: &mut Formatter<'_>) -> fmt::Result {
        let name = match opcode(self.word) {
            50 => "lwc2",
            54 => "ldc2",
            58 => "swc2",
            62 => "sdc2",
            _ => return write!(f, "cop2 {:#x}", self.word & 0x03ff_ffff),
        };
        write!(f, "{name} ${}, ", rt(self.word))?;
        self.memory(f)
    }

    fn operands(self, op: Op, f: &mut Formatter<'_>) -> fmt::Result {
        let word = self.word;
        let (source, second, dest) = (general(rs(word)), general(rt(word)), general(rd(word)));
        let signed = Signed(signed_immediate(word));
        match op {
            Op::Sync | Op::Eret | Op::Tlbr | Op::Tlbwi | Op::Tlbwr | Op::Tlbp => Ok(()),
            Op::Syscall | Op::Break => match word >> 6 & 0xf_ffff {
                0 => Ok(()),
                code => write!(f, " {code:#x}"),
            },
            Op::Sll
            | Op::Srl
            | Op::Sra
            | Op::Dsll
            | Op::Dsrl
            | Op::Dsra
            | Op::Dsll32
            | Op::Dsrl32
            | Op::Dsra32 => write!(f, " {dest}, {second}, {}", sa(word)),
            Op::Sllv | Op::Srlv | Op::Srav | Op::Dsllv | Op::Dsrlv | Op::Dsrav => {
                write!(f, " {dest}, {second}, {source}")
            }
            Op::J | Op::Jal => write!(f, " {:#x}", self.region()),
            Op::Jalr if rd(word) != 31 => write!(f, " {dest}, {source}"),
            Op::Jr | Op::Jalr | Op::Mthi | Op::Mtlo => write!(f, " {source}"),
            Op::Mfhi | Op::Mflo => write!(f, " {dest}"),
            Op::Beq | Op::Bne | Op::Beql | Op::Bnel => {
                write!(f, " {source}, {second}, {:#x}", self.relative())
            }
            Op::Blez
            | Op::Bgtz
            | Op::Blezl
            | Op::Bgtzl
            | Op::Bltz
            | Op::Bgez
            | Op::Bltzl
            | Op::Bgezl
            | Op::Bltzal
            | Op::Bgezal
            | Op::Bltzall
            | Op::Bgezall => write!(f, " {source}, {:#x}", self.relative()),
            Op::Bc1f | Op::Bc1t | Op::Bc1fl | Op::Bc1tl => write!(f, " {:#x}", self.relative()),
            Op::Tge
            | Op::Tgeu
            | Op::Tlt
            | Op::Tltu
            | Op::Teq
            | Op::Tne
            | Op::Mult
            | Op::Multu
            | Op::Div
            | Op::Divu
            | Op::Dmult
            | Op::Dmultu
            | Op::Ddiv
            | Op::Ddivu => write!(f, " {source}, {second}"),
            Op::Tgei | Op::Tgeiu | Op::Tlti | Op::Tltiu | Op::Teqi | Op::Tnei => {
                write!(f, " {source}, {signed}")
            }
            Op::Addi | Op::Addiu | Op::Slti | Op::Sltiu | Op::Daddi | Op::Daddiu => {
                write!(f, " {second}, {source}, {signed}")
            }
            Op::Andi | Op::Ori | Op::Xori => {
                write!(f, " {second}, {source}, {:#x}", immediate(word))
            }
            Op::Lui => write!(f, " {second}, {:#x}", immediate(word)),
            Op::Mfc0 | Op::Dmfc0 | Op::Mtc0 | Op::Dmtc0 => match Register::from_index(rd(word)) {
                Register::Reserved => write!(f, " {second}, ${}", rd(word)),
                register => write!(f, " {second}, {register:?}"),
            },
            Op::Mfc1 | Op::Dmfc1 | Op::Mtc1 | Op::Dmtc1 => write!(f, " {second}, $f{}", rd(word)),
            Op::Cfc1 | Op::Ctc1 => write!(f, " {second}, ${}", rd(word)),
            Op::Lwc1 | Op::Ldc1 | Op::Swc1 | Op::Sdc1 => {
                write!(f, " $f{}, ", rt(word))?;
                self.memory(f)
            }
            Op::Cache => {
                write!(f, " {:#x}, ", rt(word))?;
                self.memory(f)
            }
            // The other rows from 26 up are loads and stores.
            _ if opcode(word) >= 26 => {
                write!(f, " {second}, ")?;
                self.memory(f)
            }
            _ => write!(f, " {dest}, {source}, {second}"),
        }
    }
}

impl Display for Instruction {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let op = decode(self.word);
        if matches!(op, Op::Rsvd | Op::Cop0Invalid) {
            return write!(f, ".word {:#010x}", self.word);
        }
        if op == Op::Cop2 {
            return self.second_unit(f);
        }
        if let Some(result) = self.alias(op, f) {
            return result;
        }
        if let Some(result) = self.float(op, f) {
            return result;
        }
        write!(Lower(f), "{op:?}")?;
        self.operands(op, f)
    }
}

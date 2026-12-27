// SPDX-License-Identifier: MPL-2.0
//! Disassembly in the usual MIPS assembler form, with the register names
//! of the calling convention the firmware uses (reference \[1]).

use crate::decode::{Op, Word, decode};
use core::fmt;

/// Names of the general registers.
pub const REGISTER_NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6",
    "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp",
    "ra",
];

/// The name of a coprocessor 0 register, if it has one.
#[must_use]
pub const fn cop0_name(index: u8) -> Option<&'static str> {
    Some(match index {
        3 => "bpc",
        5 => "bda",
        6 => "tar",
        7 => "dcic",
        8 => "badvaddr",
        9 => "bdam",
        11 => "bpcm",
        12 => "sr",
        13 => "cause",
        14 => "epc",
        15 => "prid",
        _ => return None,
    })
}

/// One instruction at an address, printed by its `Display` form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Disassembly {
    /// Address of the instruction; branch targets depend on it.
    pub address: u32,
    /// The instruction word.
    pub word: Word,
}

/// The operands an operation prints, in assembler order.
enum Operands {
    None,
    /// `rd, rt, amount`
    ShiftConstant,
    /// `rd, rt, rs`
    ShiftVariable,
    /// `rd, rs, rt`
    Three,
    /// `rs, rt`
    Pair,
    /// `rs`
    Source,
    /// `rd`
    Destination,
    /// `rd, rs`, or `rs` alone when `rd` is `ra`
    Link,
    /// `rt, rs, signed immediate`
    Signed,
    /// `rt, rs, unsigned immediate`
    Unsigned,
    /// `rt, unsigned immediate`
    Upper,
    /// `rs, rt, target`
    BranchPair,
    /// `rs, target`
    Branch,
    /// `target`
    BranchCondition,
    /// Absolute target.
    Jump,
    /// `rt, offset(rs)`
    Memory,
    /// `coprocessor register, offset(rs)`
    MemoryCop2,
    /// `rt, coprocessor 0 register`
    Cop0,
    /// `rt, coprocessor 2 register`
    Cop2,
    /// The code field of a trap, if it is not zero.
    Code,
    /// The 25-bit operand.
    Command,
    /// The whole word.
    Raw,
}

/// The mnemonic and the operand form of an operation.
const fn form(op: Op) -> (&'static str, Operands) {
    use Operands as F;
    match op {
        Op::Sll => ("sll", F::ShiftConstant),
        Op::Srl => ("srl", F::ShiftConstant),
        Op::Sra => ("sra", F::ShiftConstant),
        Op::Sllv => ("sllv", F::ShiftVariable),
        Op::Srlv => ("srlv", F::ShiftVariable),
        Op::Srav => ("srav", F::ShiftVariable),
        Op::Jr => ("jr", F::Source),
        Op::Jalr => ("jalr", F::Link),
        Op::Syscall => ("syscall", F::Code),
        Op::Break => ("break", F::Code),
        Op::Mfhi => ("mfhi", F::Destination),
        Op::Mthi => ("mthi", F::Source),
        Op::Mflo => ("mflo", F::Destination),
        Op::Mtlo => ("mtlo", F::Source),
        Op::Mult => ("mult", F::Pair),
        Op::Multu => ("multu", F::Pair),
        Op::Div => ("div", F::Pair),
        Op::Divu => ("divu", F::Pair),
        Op::Add => ("add", F::Three),
        Op::Addu => ("addu", F::Three),
        Op::Sub => ("sub", F::Three),
        Op::Subu => ("subu", F::Three),
        Op::And => ("and", F::Three),
        Op::Or => ("or", F::Three),
        Op::Xor => ("xor", F::Three),
        Op::Nor => ("nor", F::Three),
        Op::Slt => ("slt", F::Three),
        Op::Sltu => ("sltu", F::Three),
        Op::Bltz => ("bltz", F::Branch),
        Op::Bgez => ("bgez", F::Branch),
        Op::Bltzal => ("bltzal", F::Branch),
        Op::Bgezal => ("bgezal", F::Branch),
        Op::J => ("j", F::Jump),
        Op::Jal => ("jal", F::Jump),
        Op::Beq => ("beq", F::BranchPair),
        Op::Bne => ("bne", F::BranchPair),
        Op::Blez => ("blez", F::Branch),
        Op::Bgtz => ("bgtz", F::Branch),
        Op::Addi => ("addi", F::Signed),
        Op::Addiu => ("addiu", F::Signed),
        Op::Slti => ("slti", F::Signed),
        Op::Sltiu => ("sltiu", F::Signed),
        Op::Andi => ("andi", F::Unsigned),
        Op::Ori => ("ori", F::Unsigned),
        Op::Xori => ("xori", F::Unsigned),
        Op::Lui => ("lui", F::Upper),
        Op::Mfc0 => ("mfc0", F::Cop0),
        Op::Mtc0 => ("mtc0", F::Cop0),
        Op::Rfe => ("rfe", F::None),
        Op::Mfc2 => ("mfc2", F::Cop2),
        Op::Cfc2 => ("cfc2", F::Cop2),
        Op::Mtc2 => ("mtc2", F::Cop2),
        Op::Ctc2 => ("ctc2", F::Cop2),
        Op::Bc2f => ("bc2f", F::BranchCondition),
        Op::Bc2t => ("bc2t", F::BranchCondition),
        Op::Cop2Command => ("cop2", F::Command),
        Op::Lb => ("lb", F::Memory),
        Op::Lh => ("lh", F::Memory),
        Op::Lwl => ("lwl", F::Memory),
        Op::Lw => ("lw", F::Memory),
        Op::Lbu => ("lbu", F::Memory),
        Op::Lhu => ("lhu", F::Memory),
        Op::Lwr => ("lwr", F::Memory),
        Op::Sb => ("sb", F::Memory),
        Op::Sh => ("sh", F::Memory),
        Op::Swl => ("swl", F::Memory),
        Op::Sw => ("sw", F::Memory),
        Op::Swr => ("swr", F::Memory),
        Op::Lwc2 => ("lwc2", F::MemoryCop2),
        Op::Swc2 => ("swc2", F::MemoryCop2),
        Op::CoprocessorUnusable(_) | Op::Reserved => (".word", F::Raw),
    }
}

/// The name of a general register field.
fn register(field: u8) -> &'static str {
    REGISTER_NAMES[usize::from(field & 31)]
}

/// A signed 16-bit immediate as assemblers print it.
struct Immediate(Word);

impl fmt::Display for Immediate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = i32::from_ne_bytes(self.0.simm().to_ne_bytes());
        let sign = if value < 0 { "-" } else { "" };
        write!(f, "{sign}{:#x}", value.unsigned_abs())
    }
}

impl Disassembly {
    /// Static destination of a branch or jump, excluding register jumps.
    #[must_use]
    pub const fn direct_target(&self) -> Option<u32> {
        match form(decode(self.word)).1 {
            Operands::BranchPair | Operands::Branch | Operands::BranchCondition => {
                Some(self.branch_target())
            }
            Operands::Jump => Some(self.jump_target()),
            _ => None,
        }
    }

    /// The target of a relative branch at this address.
    #[must_use]
    pub const fn branch_target(&self) -> u32 {
        self.address
            .wrapping_add(4)
            .wrapping_add(self.word.simm() << 2)
    }

    /// The target of an absolute jump at this address.
    #[must_use]
    pub const fn jump_target(&self) -> u32 {
        (self.address.wrapping_add(4) & 0xf000_0000) | (self.word.target() << 2)
    }
}

impl fmt::Display for Disassembly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = self.word;
        if word.0 == 0 {
            return f.write_str("nop");
        }
        let (name, operands) = form(decode(word));
        let (rs, rt, rd) = (
            register(word.rs()),
            register(word.rt()),
            register(word.rd()),
        );
        let offset = Immediate(word);
        f.write_str(name)?;
        match operands {
            Operands::None => Ok(()),
            Operands::ShiftConstant => write!(f, " {rd}, {rt}, {}", word.shamt()),
            Operands::ShiftVariable => write!(f, " {rd}, {rt}, {rs}"),
            Operands::Three => write!(f, " {rd}, {rs}, {rt}"),
            Operands::Pair => write!(f, " {rs}, {rt}"),
            Operands::Source => write!(f, " {rs}"),
            Operands::Destination => write!(f, " {rd}"),
            Operands::Link if word.rd() == 31 => write!(f, " {rs}"),
            Operands::Link => write!(f, " {rd}, {rs}"),
            Operands::Signed => write!(f, " {rt}, {rs}, {offset}"),
            Operands::Unsigned => write!(f, " {rt}, {rs}, {:#x}", word.imm()),
            Operands::Upper => write!(f, " {rt}, {:#x}", word.imm()),
            Operands::BranchPair => write!(f, " {rs}, {rt}, {:#010x}", self.branch_target()),
            Operands::Branch => write!(f, " {rs}, {:#010x}", self.branch_target()),
            Operands::BranchCondition => write!(f, " {:#010x}", self.branch_target()),
            Operands::Jump => write!(f, " {:#010x}", self.jump_target()),
            Operands::Memory => write!(f, " {rt}, {offset}({rs})"),
            Operands::MemoryCop2 => write!(f, " ${}, {offset}({rs})", word.rt()),
            Operands::Cop0 => match cop0_name(word.rd()) {
                Some(name) => write!(f, " {rt}, {name}"),
                None => write!(f, " {rt}, ${}", word.rd()),
            },
            Operands::Cop2 => write!(f, " {rt}, ${}", word.rd()),
            Operands::Code => match (word.0 >> 6) & 0xf_ffff {
                0 => Ok(()),
                code => write!(f, " {code:#x}"),
            },
            Operands::Command => write!(f, " {:#09x}", word.command()),
            Operands::Raw => write!(f, " {:#010x}", word.0),
        }
    }
}

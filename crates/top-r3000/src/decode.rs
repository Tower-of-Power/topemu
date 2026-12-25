// SPDX-License-Identifier: MPL-2.0
//! Instruction word fields and the MIPS I decode table (specification note 1).

/// One 32-bit instruction word.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Word(pub u32);

impl Word {
    /// Primary opcode, bits 31..26.
    #[must_use]
    pub const fn opcode(self) -> u8 {
        (self.0 >> 26) as u8
    }

    /// Source register field, bits 25..21.
    #[must_use]
    pub const fn rs(self) -> u8 {
        ((self.0 >> 21) & 31) as u8
    }

    /// Target register field, bits 20..16.
    #[must_use]
    pub const fn rt(self) -> u8 {
        ((self.0 >> 16) & 31) as u8
    }

    /// Destination register field, bits 15..11.
    #[must_use]
    pub const fn rd(self) -> u8 {
        ((self.0 >> 11) & 31) as u8
    }

    /// Shift amount field, bits 10..6.
    #[must_use]
    pub const fn shamt(self) -> u8 {
        ((self.0 >> 6) & 31) as u8
    }

    /// Function field, bits 5..0.
    #[must_use]
    pub const fn funct(self) -> u8 {
        (self.0 & 63) as u8
    }

    /// Immediate field, bits 15..0, zero extended.
    #[must_use]
    pub const fn imm(self) -> u32 {
        self.0 & 0xffff
    }

    /// Immediate field, bits 15..0, sign extended to 32 bits.
    #[must_use]
    pub const fn simm(self) -> u32 {
        ((self.0 & 0xffff) ^ 0x8000).wrapping_sub(0x8000)
    }

    /// Jump target field, bits 25..0.
    #[must_use]
    pub const fn target(self) -> u32 {
        self.0 & 0x03ff_ffff
    }

    /// The 25-bit operand of a coprocessor command.
    #[must_use]
    pub const fn command(self) -> u32 {
        self.0 & 0x01ff_ffff
    }
}

/// A decoded MIPS I operation \[2].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    Sll,
    Srl,
    Sra,
    Sllv,
    Srlv,
    Srav,
    Jr,
    Jalr,
    Syscall,
    Break,
    Mfhi,
    Mthi,
    Mflo,
    Mtlo,
    Mult,
    Multu,
    Div,
    Divu,
    Add,
    Addu,
    Sub,
    Subu,
    And,
    Or,
    Xor,
    Nor,
    Slt,
    Sltu,
    Bltz,
    Bgez,
    Bltzal,
    Bgezal,
    J,
    Jal,
    Beq,
    Bne,
    Blez,
    Bgtz,
    Addi,
    Addiu,
    Slti,
    Sltiu,
    Andi,
    Ori,
    Xori,
    Lui,
    Mfc0,
    Mtc0,
    Rfe,
    Mfc2,
    Cfc2,
    Mtc2,
    Ctc2,
    /// Branch if the coprocessor-2 condition is false (note 12).
    Bc2f,
    /// Branch if the coprocessor-2 condition is true (note 12).
    Bc2t,
    /// A coprocessor-2 command with a 25-bit operand.
    Cop2Command,
    Lb,
    Lh,
    Lwl,
    Lw,
    Lbu,
    Lhu,
    Lwr,
    Sb,
    Sh,
    Swl,
    Sw,
    Swr,
    Lwc2,
    Swc2,
    /// An instruction of a coprocessor this core does not have (note 12).
    CoprocessorUnusable(u8),
    /// An encoding outside the implemented set.
    Reserved,
}

/// Execution path of an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    /// Register and immediate arithmetic, `HI` / `LO` moves, multiply, divide.
    Arithmetic,
    /// Jumps and branches: the next instruction is a delay slot.
    Control,
    /// Loads and stores, including the coprocessor-2 forms.
    Memory,
    /// Coprocessor moves, commands and `RFE`.
    Coprocessor,
    /// Always raises an exception.
    Trap,
}

impl Op {
    /// The execution path of this operation.
    #[must_use]
    pub const fn class(self) -> Class {
        match self {
            Self::Jr
            | Self::Jalr
            | Self::Bltz
            | Self::Bgez
            | Self::Bltzal
            | Self::Bgezal
            | Self::J
            | Self::Jal
            | Self::Beq
            | Self::Bne
            | Self::Blez
            | Self::Bgtz
            | Self::Bc2f
            | Self::Bc2t => Class::Control,
            Self::Lb
            | Self::Lh
            | Self::Lwl
            | Self::Lw
            | Self::Lbu
            | Self::Lhu
            | Self::Lwr
            | Self::Sb
            | Self::Sh
            | Self::Swl
            | Self::Sw
            | Self::Swr
            | Self::Lwc2
            | Self::Swc2 => Class::Memory,
            Self::Mfc0
            | Self::Mtc0
            | Self::Rfe
            | Self::Mfc2
            | Self::Cfc2
            | Self::Mtc2
            | Self::Ctc2
            | Self::Cop2Command => Class::Coprocessor,
            Self::Syscall | Self::Break | Self::CoprocessorUnusable(_) | Self::Reserved => {
                Class::Trap
            }
            _ => Class::Arithmetic,
        }
    }
}

/// Decodes one instruction word (specification note 1).
#[must_use]
pub const fn decode(word: Word) -> Op {
    match word.opcode() {
        0x00 => special(word.funct()),
        0x01 => regimm(word.rt()),
        0x02 => Op::J,
        0x03 => Op::Jal,
        0x04 => Op::Beq,
        0x05 => Op::Bne,
        0x06 => Op::Blez,
        0x07 => Op::Bgtz,
        0x08 => Op::Addi,
        0x09 => Op::Addiu,
        0x0a => Op::Slti,
        0x0b => Op::Sltiu,
        0x0c => Op::Andi,
        0x0d => Op::Ori,
        0x0e => Op::Xori,
        0x0f => Op::Lui,
        0x10 => cop0(word),
        0x12 => cop2(word),
        0x20 => Op::Lb,
        0x21 => Op::Lh,
        0x22 => Op::Lwl,
        0x23 => Op::Lw,
        0x24 => Op::Lbu,
        0x25 => Op::Lhu,
        0x26 => Op::Lwr,
        0x28 => Op::Sb,
        0x29 => Op::Sh,
        0x2a => Op::Swl,
        0x2b => Op::Sw,
        0x2e => Op::Swr,
        0x32 => Op::Lwc2,
        0x3a => Op::Swc2,
        // Load and store forms of coprocessor 0 (U-4502).
        0x30 | 0x38 => Op::CoprocessorUnusable(0),
        0x11 | 0x31 | 0x39 => Op::CoprocessorUnusable(1),
        0x13 | 0x33 | 0x3b => Op::CoprocessorUnusable(3),
        _ => Op::Reserved,
    }
}

/// Opcode 0: selection by the function field.
const fn special(funct: u8) -> Op {
    match funct {
        0x00 => Op::Sll,
        0x02 => Op::Srl,
        0x03 => Op::Sra,
        0x04 => Op::Sllv,
        0x06 => Op::Srlv,
        0x07 => Op::Srav,
        0x08 => Op::Jr,
        0x09 => Op::Jalr,
        0x0c => Op::Syscall,
        0x0d => Op::Break,
        0x10 => Op::Mfhi,
        0x11 => Op::Mthi,
        0x12 => Op::Mflo,
        0x13 => Op::Mtlo,
        0x18 => Op::Mult,
        0x19 => Op::Multu,
        0x1a => Op::Div,
        0x1b => Op::Divu,
        0x20 => Op::Add,
        0x21 => Op::Addu,
        0x22 => Op::Sub,
        0x23 => Op::Subu,
        0x24 => Op::And,
        0x25 => Op::Or,
        0x26 => Op::Xor,
        0x27 => Op::Nor,
        0x2a => Op::Slt,
        0x2b => Op::Sltu,
        _ => Op::Reserved,
    }
}

/// Opcode 1, decoded partially as this core does (note 1, U-4502).
const fn regimm(rt: u8) -> Op {
    let greater_or_equal = rt & 1 != 0;
    let link = rt & 0x1e == 0x10;
    match (greater_or_equal, link) {
        (false, false) => Op::Bltz,
        (true, false) => Op::Bgez,
        (false, true) => Op::Bltzal,
        (true, true) => Op::Bgezal,
    }
}

/// Opcode 16: the system control coprocessor.
const fn cop0(word: Word) -> Op {
    match word.rs() {
        0x00 => Op::Mfc0,
        0x04 => Op::Mtc0,
        // Branches on the coprocessor-0 condition do not exist (note 12).
        0x08 => Op::CoprocessorUnusable(0),
        rs if rs >= 0x10 && word.funct() == 0x10 => Op::Rfe,
        _ => Op::Reserved,
    }
}

/// Opcode 18: the geometry coprocessor.
const fn cop2(word: Word) -> Op {
    match word.rs() {
        0x00 => Op::Mfc2,
        0x02 => Op::Cfc2,
        0x04 => Op::Mtc2,
        0x06 => Op::Ctc2,
        0x08 if word.rt() & 1 == 0 => Op::Bc2f,
        0x08 => Op::Bc2t,
        rs if rs >= 0x10 => Op::Cop2Command,
        _ => Op::Reserved,
    }
}

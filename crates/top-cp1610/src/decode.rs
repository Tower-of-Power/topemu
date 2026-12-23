// SPDX-License-Identifier: MPL-2.0
//! Instruction decode: the full 1024-entry opcode space \[1].

/// The bits of a fetched word that the processor decodes.
pub const DECLE_MASK: u16 = 0x03ff;

/// Operations on one register (`$008`–`$02F`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Unary {
    /// `INCR`: add one. Sets S and Z.
    Incr,
    /// `DECR`: subtract one. Sets S and Z.
    Decr,
    /// `COMR`: one's complement. Sets S and Z.
    Comr,
    /// `NEGR`: two's complement. Sets S, Z, O and C.
    Negr,
    /// `ADCR`: add the carry flag. Sets S, Z, O and C.
    Adcr,
}

/// Shift and rotate operations on R0..R3 (`$040`–`$07F`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ShiftKind {
    /// `SWAP`: exchange the bytes (by one) or copy the low byte up (by two).
    Swap,
    /// `SLL`: shift left, zeros in.
    Sll,
    /// `RLC`: rotate left through C (and O when by two).
    Rlc,
    /// `SLLC`: shift left into C (and O when by two).
    Sllc,
    /// `SLR`: shift right, zeros in.
    Slr,
    /// `SAR`: shift right, sign kept.
    Sar,
    /// `RRC`: rotate right through C (and O when by two).
    Rrc,
    /// `SARC`: shift right, sign kept, into C (and O when by two).
    Sarc,
}

impl ShiftKind {
    const fn from_field(field: u8) -> Self {
        match field & 7 {
            0 => Self::Swap,
            1 => Self::Sll,
            2 => Self::Rlc,
            3 => Self::Sllc,
            4 => Self::Slr,
            5 => Self::Sar,
            6 => Self::Rrc,
            _ => Self::Sarc,
        }
    }
}

/// Two-operand operations, shared by the register and the memory forms.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Alu {
    /// `MOVR` (sets S and Z) or `MVI` (sets nothing).
    Mov,
    /// `ADDR` / `ADD`.
    Add,
    /// `SUBR` / `SUB`.
    Sub,
    /// `CMPR` / `CMP`: subtract without storing.
    Cmp,
    /// `ANDR` / `AND`.
    And,
    /// `XORR` / `XOR`.
    Xor,
}

/// Addressing mode of the memory forms (`$240`–`$3FF`), bits 5:3.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Mode {
    /// The address is the next word of the program.
    Direct,
    /// The address is in register 1..=7. R4, R5 and R7 advance after the
    /// access (R7 gives immediate mode). R6 is the stack: it advances after
    /// a write and steps back before a read.
    Indirect(u8),
}

impl Mode {
    const fn from_field(field: u8) -> Self {
        match field & 7 {
            0 => Self::Direct,
            reg => Self::Indirect(reg),
        }
    }
}

/// One decoded instruction word.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Op {
    /// `HLT`: stop until reset.
    Hlt,
    /// `SDBD`: the next instruction reads double-byte data.
    Sdbd,
    /// `EIS`: enable interrupts.
    Eis,
    /// `DIS`: disable interrupts.
    Dis,
    /// `J`, `JE`, `JD`, `JSR`, `JSRE`, `JSRD`: two more decles follow.
    Jump,
    /// `TCI`: pulse the terminate-current-interrupt output.
    Tci,
    /// `CLRC`: clear carry.
    Clrc,
    /// `SETC`: set carry.
    Setc,
    /// `INCR`, `DECR`, `COMR`, `NEGR`, `ADCR`.
    Single { op: Unary, reg: u8 },
    /// `GSWD`: store the status word in R0..R3.
    Gswd { reg: u8 },
    /// `NOP`.
    Nop,
    /// `SIN`: pulse the software-interrupt output.
    Sin,
    /// `RSWD`: load the status word from a register.
    Rswd { reg: u8 },
    /// Shift or rotate R0..R3 by one or two positions.
    Shift {
        kind: ShiftKind,
        reg: u8,
        twice: bool,
    },
    /// `MOVR`, `ADDR`, `SUBR`, `CMPR`, `ANDR`, `XORR`.
    Register { op: Alu, src: u8, dst: u8 },
    /// Conditional branch; a displacement word follows.
    Branch {
        condition: u8,
        external: bool,
        backward: bool,
    },
    /// `MVO`: store a register.
    Mvo { mode: Mode, reg: u8 },
    /// `MVI`, `ADD`, `SUB`, `CMP`, `AND`, `XOR` with a memory operand.
    Memory { op: Alu, mode: Mode, reg: u8 },
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the value is masked to three bits"
)]
const fn low3(word: u16) -> u8 {
    (word & 7) as u8
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the value is masked to four bits"
)]
const fn low4(word: u16) -> u8 {
    (word & 0xf) as u8
}

const fn decode_low(reg: u8, mid: u8) -> Op {
    match mid {
        0 => match reg {
            0 => Op::Hlt,
            1 => Op::Sdbd,
            2 => Op::Eis,
            3 => Op::Dis,
            4 => Op::Jump,
            5 => Op::Tci,
            6 => Op::Clrc,
            _ => Op::Setc,
        },
        1 => Op::Single {
            op: Unary::Incr,
            reg,
        },
        2 => Op::Single {
            op: Unary::Decr,
            reg,
        },
        3 => Op::Single {
            op: Unary::Comr,
            reg,
        },
        4 => Op::Single {
            op: Unary::Negr,
            reg,
        },
        5 => Op::Single {
            op: Unary::Adcr,
            reg,
        },
        6 => match reg {
            0..=3 => Op::Gswd { reg },
            4 | 5 => Op::Nop,
            _ => Op::Sin,
        },
        _ => Op::Rswd { reg },
    }
}

const fn alu(group: u16) -> Alu {
    match group {
        0 => Alu::Mov,
        1 => Alu::Add,
        2 => Alu::Sub,
        3 => Alu::Cmp,
        4 => Alu::And,
        _ => Alu::Xor,
    }
}

/// Decodes one instruction word. Bits above the tenth are ignored.
#[must_use]
pub const fn decode(decle: u16) -> Op {
    let word = decle & DECLE_MASK;
    let reg = low3(word);
    let mid = low3(word >> 3);
    match word >> 6 {
        0 => decode_low(reg, mid),
        1 => Op::Shift {
            kind: ShiftKind::from_field(mid),
            reg: reg & 3,
            twice: reg & 4 != 0,
        },
        group @ 2..=7 => Op::Register {
            op: alu(group - 2),
            src: mid,
            dst: reg,
        },
        8 => Op::Branch {
            condition: low4(word),
            external: word & 0x10 != 0,
            backward: word & 0x20 != 0,
        },
        9 => Op::Mvo {
            mode: Mode::from_field(mid),
            reg,
        },
        group => Op::Memory {
            op: alu(group - 10),
            mode: Mode::from_field(mid),
            reg,
        },
    }
}

impl Op {
    /// Whether an interrupt or a bus grant may follow this instruction
    /// (lib.rs note 3).
    #[must_use]
    pub const fn interruptible(self) -> bool {
        !matches!(
            self,
            Self::Sdbd
                | Self::Eis
                | Self::Dis
                | Self::Tci
                | Self::Clrc
                | Self::Setc
                | Self::Shift { .. }
                | Self::Mvo { .. }
        )
    }

    /// Number of words the instruction occupies in the program.
    #[must_use]
    pub const fn length(self) -> u8 {
        match self {
            Self::Jump => 3,
            Self::Branch { .. }
            | Self::Mvo {
                mode: Mode::Direct | Mode::Indirect(7),
                ..
            }
            | Self::Memory {
                mode: Mode::Direct | Mode::Indirect(7),
                ..
            } => 2,
            _ => 1,
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Instruction decode of the SCC68070.
//!
//! # Overview
//!
//! The SCC68070 executes the MC68000 instruction set unchanged: the
//! specification claims object code compatibility and lists no added
//! instruction. Official \[1] §6. This module maps a 16-bit operation word
//! to its instruction. The encodings are those of the M68000 family
//! programmer's reference \[2].
//!
//! # Opcode map
//!
//! | Bits 15–12 | Group |
//! |---|---|
//! | `0` | immediate logic and arithmetic, bit operations, `MOVEP` |
//! | `1`, `2`, `3` | `MOVE` byte, long, word; `MOVEA` |
//! | `4` | miscellaneous: `NEGX`, `CLR`, `NEG`, `NOT`, status moves, `NBCD`, `SWAP`, `PEA`, `EXT`, `MOVEM`, `TST`, `TAS`, `TRAP`, `LINK`, `UNLK`, `RESET`, `NOP`, `STOP`, `RTE`, `RTS`, `TRAPV`, `RTR`, `JSR`, `JMP`, `CHK`, `LEA` |
//! | `5` | `ADDQ`, `SUBQ`, `Scc`, `DBcc` |
//! | `6` | `BRA`, `BSR`, `Bcc` |
//! | `7` | `MOVEQ` |
//! | `8` | `OR`, `DIVU`, `DIVS`, `SBCD` |
//! | `9` | `SUB`, `SUBX`, `SUBA` |
//! | `A` | unimplemented, vector 10 |
//! | `B` | `CMP`, `CMPA`, `CMPM`, `EOR` |
//! | `C` | `AND`, `MULU`, `MULS`, `ABCD`, `EXG` |
//! | `D` | `ADD`, `ADDX`, `ADDA` |
//! | `E` | shifts and rotates |
//! | `F` | unimplemented, vector 11 |
//!
//! # Behaviour and quirks
//!
//! 1. **MC68010 additions are absent.** `MOVE` from CCR (`42C0`), `RTD`
//!    (`4E74`), `MOVEC` (`4E7A`, `4E7B`) and `MOVES` (`0E00`) decode as
//!    illegal. Inferred from the instruction list in \[1], which has none of
//!    them, although the stack frames follow the MC68010 style.
//! 2. **Effective address legality is not checked here.** An operation word
//!    whose addressing mode is not allowed for its instruction still decodes
//!    to that instruction. The legality table belongs to the addressing
//!    ticket (plan ticket C3) and must turn those words into
//!    [`Op::Illegal`].
//! 3. **`MOVE` from SR** decodes as an ordinary instruction; its privilege is
//!    [U-4602].
//! 4. **Decoding is not timing.** Clock counts are in `timing`.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §6 and Tables 11–23.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*, section 8,
//!   operation code map.
//!
//! [U-4602]: ../../../docs/unknowns/U-4602-cdi-scc68070-move-from-sr.md

/// Operand size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Size {
    Byte,
    Word,
    Long,
}

impl Size {
    /// Decodes the usual size field (bits 7–6): `00` byte, `01` word, `10`
    /// long. `11` selects another instruction.
    #[must_use]
    pub const fn from_field(bits: u16) -> Option<Self> {
        match bits & 3 {
            0 => Some(Self::Byte),
            1 => Some(Self::Word),
            2 => Some(Self::Long),
            _ => None,
        }
    }

    /// Operand bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long => 4,
        }
    }
}

/// Shift and rotate families, in their 2-bit encoding order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShiftKind {
    Arithmetic,
    Logical,
    RotateExtend,
    Rotate,
}

impl ShiftKind {
    #[must_use]
    pub const fn from_field(bits: u16) -> Self {
        match bits & 3 {
            0 => Self::Arithmetic,
            1 => Self::Logical,
            2 => Self::RotateExtend,
            _ => Self::Rotate,
        }
    }
}

/// Bit operations, in their 2-bit encoding order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitOp {
    Test,
    Change,
    Clear,
    Set,
}

impl BitOp {
    #[must_use]
    pub const fn from_field(bits: u16) -> Self {
        match bits & 3 {
            0 => Self::Test,
            1 => Self::Change,
            2 => Self::Clear,
            _ => Self::Set,
        }
    }
}

/// Destination of an immediate logic instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogicTarget {
    Operand(Size),
    Ccr,
    Sr,
}

/// A decoded operation word. Register numbers, conditions, quick data and
/// the addressing mode are read from the word with the field functions of
/// this module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    Ori(LogicTarget),
    Andi(LogicTarget),
    Eori(LogicTarget),
    Subi(Size),
    Addi(Size),
    Cmpi(Size),
    /// `BTST`, `BCHG`, `BCLR`, `BSET`; `dynamic` = bit number in a register.
    Bit {
        op: BitOp,
        dynamic: bool,
    },
    Movep {
        long: bool,
        to_memory: bool,
    },
    Move(Size),
    Movea(Size),
    Negx(Size),
    MoveFromSr,
    Clr(Size),
    Neg(Size),
    MoveToCcr,
    Not(Size),
    MoveToSr,
    Nbcd,
    Swap,
    Pea,
    Ext {
        long: bool,
    },
    Movem {
        long: bool,
        to_memory: bool,
    },
    Tst(Size),
    Tas,
    Trap,
    Link,
    Unlk,
    MoveUsp {
        to_usp: bool,
    },
    Reset,
    Nop,
    Stop,
    Rte,
    Rts,
    Trapv,
    Rtr,
    Jsr,
    Jmp,
    Chk,
    Lea,
    Addq(Size),
    Subq(Size),
    Scc,
    Dbcc,
    Bra,
    Bsr,
    Bcc,
    Moveq,
    Or {
        size: Size,
        to_memory: bool,
    },
    Divu,
    Divs,
    Sbcd,
    Sub {
        size: Size,
        to_memory: bool,
    },
    Subx(Size),
    Suba {
        long: bool,
    },
    Cmp(Size),
    Cmpa {
        long: bool,
    },
    Cmpm(Size),
    Eor(Size),
    And {
        size: Size,
        to_memory: bool,
    },
    Mulu,
    Muls,
    Abcd,
    Exg,
    Add {
        size: Size,
        to_memory: bool,
    },
    Addx(Size),
    Adda {
        long: bool,
    },
    /// Register shift or rotate; `count_in_register` selects a data register
    /// count over the 3-bit immediate.
    Shift {
        kind: ShiftKind,
        left: bool,
        size: Size,
        count_in_register: bool,
    },
    /// Memory shift or rotate by one, word size.
    ShiftMemory {
        kind: ShiftKind,
        left: bool,
    },
    /// Line `A`: vector 10.
    LineA,
    /// Line `F`: vector 11.
    LineF,
    /// Vector 4, including the defined `ILLEGAL` word `4AFC`.
    Illegal,
}

/// Addressing mode field, bits 5–3.
#[must_use]
pub const fn ea_mode(word: u16) -> u8 {
    ((word >> 3) & 7) as u8
}

/// Addressing register field, bits 2–0.
#[must_use]
pub const fn ea_register(word: u16) -> u8 {
    (word & 7) as u8
}

/// Register field in bits 11–9. Also the quick data of `ADDQ` and `SUBQ`
/// and the count of a register shift, where 0 means 8.
#[must_use]
pub const fn register9(word: u16) -> u8 {
    ((word >> 9) & 7) as u8
}

/// Condition field of `Bcc`, `Scc` and `DBcc`, bits 11–8.
#[must_use]
pub const fn condition(word: u16) -> u8 {
    ((word >> 8) & 0xf) as u8
}

/// Destination mode and register of a `MOVE`, bits 8–6 and 11–9.
#[must_use]
pub const fn move_destination(word: u16) -> (u8, u8) {
    (((word >> 6) & 7) as u8, register9(word))
}

const fn bit8(word: u16) -> bool {
    word & 0x0100 != 0
}

const fn size_field(word: u16) -> Option<Size> {
    Size::from_field(word >> 6)
}

/// Decodes one operation word (quirk 2: without the legality check of the
/// addressing mode).
#[must_use]
pub const fn decode(word: u16) -> Op {
    match word >> 12 {
        0x0 => line_0(word),
        0x1 => move_op(word, Size::Byte),
        0x2 => move_op(word, Size::Long),
        0x3 => move_op(word, Size::Word),
        0x4 => line_4(word),
        0x5 => line_5(word),
        0x6 => match condition(word) {
            0 => Op::Bra,
            1 => Op::Bsr,
            _ => Op::Bcc,
        },
        0x7 => {
            if bit8(word) {
                Op::Illegal
            } else {
                Op::Moveq
            }
        }
        0x8 => line_8(word),
        0x9 => match size_field(word) {
            None => Op::Suba { long: bit8(word) },
            Some(size) if bit8(word) && ea_mode(word) <= 1 => Op::Subx(size),
            Some(size) => Op::Sub {
                size,
                to_memory: bit8(word),
            },
        },
        0xa => Op::LineA,
        0xb => line_b(word),
        0xc => line_c(word),
        0xd => match size_field(word) {
            None => Op::Adda { long: bit8(word) },
            Some(size) if bit8(word) && ea_mode(word) <= 1 => Op::Addx(size),
            Some(size) => Op::Add {
                size,
                to_memory: bit8(word),
            },
        },
        0xe => line_e(word),
        _ => Op::LineF,
    }
}

const fn move_op(word: u16, size: Size) -> Op {
    if move_destination(word).0 == 1 {
        // An address register destination: byte size does not exist.
        match size {
            Size::Byte => Op::Illegal,
            Size::Word | Size::Long => Op::Movea(size),
        }
    } else {
        Op::Move(size)
    }
}

const fn logic_target(word: u16) -> Option<LogicTarget> {
    match (word & 0xff, size_field(word)) {
        (0x3c, _) => Some(LogicTarget::Ccr),
        (0x7c, _) => Some(LogicTarget::Sr),
        (_, Some(size)) => Some(LogicTarget::Operand(size)),
        (_, None) => None,
    }
}

const fn line_0(word: u16) -> Op {
    if bit8(word) {
        return if ea_mode(word) == 1 {
            Op::Movep {
                long: word & 0x0040 != 0,
                to_memory: word & 0x0080 != 0,
            }
        } else {
            Op::Bit {
                op: BitOp::from_field(word >> 6),
                dynamic: true,
            }
        };
    }
    match register9(word) {
        0 => match logic_target(word) {
            Some(target) => Op::Ori(target),
            None => Op::Illegal,
        },
        1 => match logic_target(word) {
            Some(target) => Op::Andi(target),
            None => Op::Illegal,
        },
        2 => match size_field(word) {
            Some(size) => Op::Subi(size),
            None => Op::Illegal,
        },
        3 => match size_field(word) {
            Some(size) => Op::Addi(size),
            None => Op::Illegal,
        },
        4 => Op::Bit {
            op: BitOp::from_field(word >> 6),
            dynamic: false,
        },
        5 => match logic_target(word) {
            Some(target) => Op::Eori(target),
            None => Op::Illegal,
        },
        6 => match size_field(word) {
            Some(size) => Op::Cmpi(size),
            None => Op::Illegal,
        },
        // Quirk 1: `MOVES` is absent.
        _ => Op::Illegal,
    }
}

const fn line_4(word: u16) -> Op {
    if bit8(word) {
        return match (word >> 6) & 3 {
            2 => Op::Chk,
            3 => Op::Lea,
            _ => Op::Illegal,
        };
    }
    let size = size_field(word);
    let data_register = ea_mode(word) == 0;
    match (register9(word), size) {
        (0, Some(size)) => Op::Negx(size),
        (0, None) => Op::MoveFromSr,
        (1, Some(size)) => Op::Clr(size),
        (2, Some(size)) => Op::Neg(size),
        (2, None) => Op::MoveToCcr,
        (3, Some(size)) => Op::Not(size),
        (3, None) => Op::MoveToSr,
        (4, Some(Size::Byte)) => Op::Nbcd,
        (4, Some(Size::Word)) => {
            if data_register {
                Op::Swap
            } else {
                Op::Pea
            }
        }
        (4, Some(Size::Long) | None) => {
            let long = size.is_none();
            if data_register {
                Op::Ext { long }
            } else {
                Op::Movem {
                    long,
                    to_memory: true,
                }
            }
        }
        (5, Some(size)) => Op::Tst(size),
        (5, None) => {
            if word == 0x4afc {
                Op::Illegal
            } else {
                Op::Tas
            }
        }
        (6, Some(Size::Long)) => Op::Movem {
            long: false,
            to_memory: false,
        },
        (6, None) => Op::Movem {
            long: true,
            to_memory: false,
        },
        (7, _) => line_4e(word),
        // Quirk 1: `MOVE` from CCR (`42C0`) is absent; `4C00`–`4C7F` are
        // unassigned.
        _ => Op::Illegal,
    }
}

const fn line_4e(word: u16) -> Op {
    match (word >> 6) & 3 {
        1 => match ea_mode(word) {
            0 | 1 => Op::Trap,
            2 => Op::Link,
            3 => Op::Unlk,
            4 => Op::MoveUsp { to_usp: true },
            5 => Op::MoveUsp { to_usp: false },
            6 => match word & 7 {
                0 => Op::Reset,
                1 => Op::Nop,
                2 => Op::Stop,
                3 => Op::Rte,
                5 => Op::Rts,
                6 => Op::Trapv,
                7 => Op::Rtr,
                // Quirk 1: `RTD` is absent.
                _ => Op::Illegal,
            },
            // Quirk 1: `MOVEC` is absent.
            _ => Op::Illegal,
        },
        2 => Op::Jsr,
        3 => Op::Jmp,
        _ => Op::Illegal,
    }
}

const fn line_5(word: u16) -> Op {
    match size_field(word) {
        Some(size) => {
            if bit8(word) {
                Op::Subq(size)
            } else {
                Op::Addq(size)
            }
        }
        None => {
            if ea_mode(word) == 1 {
                Op::Dbcc
            } else {
                Op::Scc
            }
        }
    }
}

const fn line_8(word: u16) -> Op {
    match size_field(word) {
        None => {
            if bit8(word) {
                Op::Divs
            } else {
                Op::Divu
            }
        }
        Some(Size::Byte) if bit8(word) && ea_mode(word) <= 1 => Op::Sbcd,
        Some(size) => Op::Or {
            size,
            to_memory: bit8(word),
        },
    }
}

const fn line_b(word: u16) -> Op {
    match size_field(word) {
        None => Op::Cmpa { long: bit8(word) },
        Some(size) => {
            if bit8(word) {
                if ea_mode(word) == 1 {
                    Op::Cmpm(size)
                } else {
                    Op::Eor(size)
                }
            } else {
                Op::Cmp(size)
            }
        }
    }
}

const fn line_c(word: u16) -> Op {
    let register_pair = bit8(word) && ea_mode(word) <= 1;
    match size_field(word) {
        None => {
            if bit8(word) {
                Op::Muls
            } else {
                Op::Mulu
            }
        }
        Some(Size::Byte) if register_pair => Op::Abcd,
        // `C140` data registers, `C148` address registers.
        Some(Size::Word) if register_pair => Op::Exg,
        // `C188` data register with address register.
        Some(Size::Long) if register_pair && ea_mode(word) == 1 => Op::Exg,
        Some(size) => Op::And {
            size,
            to_memory: bit8(word),
        },
    }
}

const fn line_e(word: u16) -> Op {
    let left = bit8(word);
    match size_field(word) {
        Some(size) => Op::Shift {
            kind: ShiftKind::from_field(word >> 3),
            left,
            size,
            count_in_register: word & 0x0020 != 0,
        },
        None => {
            if word & 0x0800 == 0 {
                Op::ShiftMemory {
                    kind: ShiftKind::from_field(word >> 9),
                    left,
                }
            } else {
                Op::Illegal
            }
        }
    }
}

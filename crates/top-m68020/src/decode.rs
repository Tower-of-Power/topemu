// SPDX-License-Identifier: MPL-2.0
//! Operation-word classification for the MC68020 instruction set.
//!
//! [`decode`] maps the first word of an instruction to its instruction
//! family from the fixed bits of the encoding. (Official \[2], the
//! instruction format of each instruction and the operation code map.)
//!
//! This is the first stage only. It does not yet reject effective-address
//! modes an instruction does not allow, and instructions that are told
//! apart by their second word (`CHK2` from `CMP2`, `MULU.L` from `MULS.L`,
//! `DIVU.L` from `DIVS.L`) share one family. Both belong to plan ticket
//! C-2; until then an encoding with an illegal addressing mode is
//! classified as its family instead of [`Mnemonic::Undefined`].

/// An instruction family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mnemonic {
    /// `ORI` to a data-alterable operand.
    Ori,
    /// `ORI` to `CCR`.
    OriToCcr,
    /// `ORI` to `SR` (privileged).
    OriToSr,
    /// `ANDI` to a data-alterable operand.
    Andi,
    /// `ANDI` to `CCR`.
    AndiToCcr,
    /// `ANDI` to `SR` (privileged).
    AndiToSr,
    /// `EORI` to a data-alterable operand.
    Eori,
    /// `EORI` to `CCR`.
    EoriToCcr,
    /// `EORI` to `SR` (privileged).
    EoriToSr,
    /// `SUBI`.
    Subi,
    /// `ADDI`.
    Addi,
    /// `CMPI`.
    Cmpi,
    /// `BTST`, register or immediate bit number.
    Btst,
    /// `BCHG`.
    Bchg,
    /// `BCLR`.
    Bclr,
    /// `BSET`.
    Bset,
    /// `MOVEP`.
    Movep,
    /// `CHK2` or `CMP2`; bit 11 of the second word selects.
    Chk2Cmp2,
    /// `CALLM` (68020 only).
    Callm,
    /// `RTM` (68020 only).
    Rtm,
    /// `CAS`.
    Cas,
    /// `CAS2`.
    Cas2,
    /// `MOVES` (privileged).
    Moves,
    /// `MOVE`.
    Move,
    /// `MOVEA`.
    Movea,
    /// `NEGX`.
    Negx,
    /// `MOVE` from `SR` (privileged from the 68010 on).
    MoveFromSr,
    /// `CLR`.
    Clr,
    /// `MOVE` from `CCR`.
    MoveFromCcr,
    /// `NEG`.
    Neg,
    /// `MOVE` to `CCR`.
    MoveToCcr,
    /// `NOT`.
    Not,
    /// `MOVE` to `SR` (privileged).
    MoveToSr,
    /// `NBCD`.
    Nbcd,
    /// `LINK` with a 32-bit displacement.
    LinkLong,
    /// `SWAP`.
    Swap,
    /// `BKPT`.
    Bkpt,
    /// `PEA`.
    Pea,
    /// `EXT.W` or `EXT.L`.
    Ext,
    /// `EXTB.L`.
    Extb,
    /// `MOVEM`, registers to memory.
    MovemToMemory,
    /// `MOVEM`, memory to registers.
    MovemToRegisters,
    /// `TST`.
    Tst,
    /// `TAS`.
    Tas,
    /// `ILLEGAL` (`$4AFC`).
    Illegal,
    /// `MULU.L` or `MULS.L`; the second word selects.
    MulLong,
    /// `DIVU.L`, `DIVS.L` and their `DIVUL` / `DIVSL` forms.
    DivLong,
    /// `TRAP #n`.
    Trap,
    /// `LINK` with a 16-bit displacement.
    Link,
    /// `UNLK`.
    Unlk,
    /// `MOVE` to or from `USP` (privileged).
    MoveUsp,
    /// `RESET` (privileged).
    Reset,
    /// `NOP`.
    Nop,
    /// `STOP` (privileged).
    Stop,
    /// `RTE` (privileged).
    Rte,
    /// `RTD`.
    Rtd,
    /// `RTS`.
    Rts,
    /// `TRAPV`.
    Trapv,
    /// `RTR`.
    Rtr,
    /// `MOVEC` (privileged).
    Movec,
    /// `JSR`.
    Jsr,
    /// `JMP`.
    Jmp,
    /// `CHK`, word or long.
    Chk,
    /// `LEA`.
    Lea,
    /// `ADDQ`.
    Addq,
    /// `SUBQ`.
    Subq,
    /// `Scc`.
    Scc,
    /// `DBcc`.
    Dbcc,
    /// `TRAPcc`.
    Trapcc,
    /// `BRA`.
    Bra,
    /// `BSR`.
    Bsr,
    /// `Bcc`.
    Bcc,
    /// `MOVEQ`.
    Moveq,
    /// `OR`.
    Or,
    /// `DIVU.W`.
    Divu,
    /// `DIVS.W`.
    Divs,
    /// `SBCD`.
    Sbcd,
    /// `PACK`.
    Pack,
    /// `UNPK`.
    Unpk,
    /// `SUB`.
    Sub,
    /// `SUBA`.
    Suba,
    /// `SUBX`.
    Subx,
    /// `CMP`.
    Cmp,
    /// `CMPA`.
    Cmpa,
    /// `CMPM`.
    Cmpm,
    /// `EOR`.
    Eor,
    /// `AND`.
    And,
    /// `MULU.W`.
    Mulu,
    /// `MULS.W`.
    Muls,
    /// `ABCD`.
    Abcd,
    /// `EXG`.
    Exg,
    /// `ADD`.
    Add,
    /// `ADDA`.
    Adda,
    /// `ADDX`.
    Addx,
    /// A shift or rotate of a data register.
    ShiftRegister,
    /// A one-bit shift or rotate of a memory word.
    ShiftMemory,
    /// `BFTST`.
    Bftst,
    /// `BFEXTU`.
    Bfextu,
    /// `BFCHG`.
    Bfchg,
    /// `BFEXTS`.
    Bfexts,
    /// `BFCLR`.
    Bfclr,
    /// `BFFFO`.
    Bfffo,
    /// `BFSET`.
    Bfset,
    /// `BFINS`.
    Bfins,
    /// Line `1010`: unimplemented, vector 10.
    LineA,
    /// Line `1111`: coprocessor interface, vector 11 with no coprocessor.
    LineF,
    /// No instruction has this encoding: illegal instruction, vector 4.
    Undefined,
}

/// Bits 5 to 3: the effective-address mode field.
const fn mode(op: u16) -> u16 {
    (op >> 3) & 7
}

/// Bits 7 and 6: the size field of most instructions.
const fn size(op: u16) -> u16 {
    (op >> 6) & 3
}

/// Bits 8 to 6: the operation-mode field.
const fn opmode(op: u16) -> u16 {
    (op >> 6) & 7
}

/// True for the two register-direct modes, which several lines reuse for
/// a different instruction.
const fn register_mode(op: u16) -> bool {
    mode(op) < 2
}

/// The family of the instruction whose first word is `op`.
#[must_use]
pub const fn decode(op: u16) -> Mnemonic {
    match op >> 12 {
        0x0 => line_0(op),
        0x1 => line_move(op, false),
        0x2 | 0x3 => line_move(op, true),
        0x4 => line_4(op),
        0x5 => line_5(op),
        0x6 => line_6(op),
        0x7 => {
            if op & 0x0100 == 0 {
                Mnemonic::Moveq
            } else {
                Mnemonic::Undefined
            }
        }
        0x8 => line_8(op),
        0x9 => arithmetic(op, Mnemonic::Sub, Mnemonic::Suba, Mnemonic::Subx),
        0xA => Mnemonic::LineA,
        0xB => line_b(op),
        0xC => line_c(op),
        0xD => arithmetic(op, Mnemonic::Add, Mnemonic::Adda, Mnemonic::Addx),
        0xE => line_e(op),
        _ => Mnemonic::LineF,
    }
}

const fn bit_operation(op: u16) -> Mnemonic {
    match size(op) {
        0 => Mnemonic::Btst,
        1 => Mnemonic::Bchg,
        2 => Mnemonic::Bclr,
        _ => Mnemonic::Bset,
    }
}

/// `ORI`, `ANDI` and `EORI`: the immediate effective address selects the
/// condition-code and status-register forms.
const fn logic_immediate(op: u16, plain: Mnemonic, ccr: Mnemonic, sr: Mnemonic) -> Mnemonic {
    if op & 0x3F != 0x3C {
        return plain;
    }
    match size(op) {
        0 => ccr,
        1 => sr,
        _ => Mnemonic::Undefined,
    }
}

/// `CAS` and, where `double` allows, `CAS2` on the immediate encoding.
const fn compare_and_swap(op: u16, double: bool) -> Mnemonic {
    if op & 0x3F != 0x3C {
        Mnemonic::Cas
    } else if double {
        Mnemonic::Cas2
    } else {
        Mnemonic::Undefined
    }
}

const fn line_0(op: u16) -> Mnemonic {
    if op & 0x0100 != 0 {
        return if mode(op) == 1 {
            Mnemonic::Movep
        } else {
            bit_operation(op)
        };
    }
    let group = (op >> 9) & 7;
    if size(op) == 3 {
        return match group {
            0..=2 => Mnemonic::Chk2Cmp2,
            3 if register_mode(op) => Mnemonic::Rtm,
            3 => Mnemonic::Callm,
            4 => bit_operation(op),
            5 => compare_and_swap(op, false),
            _ => compare_and_swap(op, true),
        };
    }
    match group {
        0 => logic_immediate(op, Mnemonic::Ori, Mnemonic::OriToCcr, Mnemonic::OriToSr),
        1 => logic_immediate(op, Mnemonic::Andi, Mnemonic::AndiToCcr, Mnemonic::AndiToSr),
        2 => Mnemonic::Subi,
        3 => Mnemonic::Addi,
        4 => bit_operation(op),
        5 => logic_immediate(op, Mnemonic::Eori, Mnemonic::EoriToCcr, Mnemonic::EoriToSr),
        6 => Mnemonic::Cmpi,
        _ => Mnemonic::Moves,
    }
}

/// Lines 1 to 3. `address` is false for the byte line, which has no
/// `MOVEA`.
const fn line_move(op: u16, address: bool) -> Mnemonic {
    if opmode(op) != 1 {
        Mnemonic::Move
    } else if address {
        Mnemonic::Movea
    } else {
        Mnemonic::Undefined
    }
}

const fn line_4(op: u16) -> Mnemonic {
    if op & 0x0100 != 0 {
        return match size(op) {
            3 if mode(op) != 0 => Mnemonic::Lea,
            3 if (op >> 9) & 7 == 4 => Mnemonic::Extb,
            0 | 2 => Mnemonic::Chk,
            _ => Mnemonic::Undefined,
        };
    }
    let wide = size(op) == 3;
    match (op >> 9) & 7 {
        0 if wide => Mnemonic::MoveFromSr,
        0 => Mnemonic::Negx,
        1 if wide => Mnemonic::MoveFromCcr,
        1 => Mnemonic::Clr,
        2 if wide => Mnemonic::MoveToCcr,
        2 => Mnemonic::Neg,
        3 if wide => Mnemonic::MoveToSr,
        3 => Mnemonic::Not,
        4 => line_48(op),
        5 if op == 0x4AFC => Mnemonic::Illegal,
        5 if wide => Mnemonic::Tas,
        5 => Mnemonic::Tst,
        6 => match size(op) {
            0 => Mnemonic::MulLong,
            1 => Mnemonic::DivLong,
            _ => Mnemonic::MovemToRegisters,
        },
        _ => line_4e(op),
    }
}

/// `$4800..=$48FF`.
const fn line_48(op: u16) -> Mnemonic {
    match (size(op), mode(op)) {
        (0, 1) => Mnemonic::LinkLong,
        (0, _) => Mnemonic::Nbcd,
        (1, 0) => Mnemonic::Swap,
        (1, 1) => Mnemonic::Bkpt,
        (1, _) => Mnemonic::Pea,
        (_, 0) => Mnemonic::Ext,
        _ => Mnemonic::MovemToMemory,
    }
}

/// `$4E00..=$4EFF`.
const fn line_4e(op: u16) -> Mnemonic {
    match size(op) {
        1 => match op & 0x3F {
            0x00..=0x0F => Mnemonic::Trap,
            0x10..=0x17 => Mnemonic::Link,
            0x18..=0x1F => Mnemonic::Unlk,
            0x20..=0x2F => Mnemonic::MoveUsp,
            0x30 => Mnemonic::Reset,
            0x31 => Mnemonic::Nop,
            0x32 => Mnemonic::Stop,
            0x33 => Mnemonic::Rte,
            0x34 => Mnemonic::Rtd,
            0x35 => Mnemonic::Rts,
            0x36 => Mnemonic::Trapv,
            0x37 => Mnemonic::Rtr,
            0x3A | 0x3B => Mnemonic::Movec,
            _ => Mnemonic::Undefined,
        },
        2 => Mnemonic::Jsr,
        3 => Mnemonic::Jmp,
        _ => Mnemonic::Undefined,
    }
}

const fn line_5(op: u16) -> Mnemonic {
    if size(op) != 3 {
        return if op & 0x0100 == 0 {
            Mnemonic::Addq
        } else {
            Mnemonic::Subq
        };
    }
    match (mode(op), op & 7) {
        (1, _) => Mnemonic::Dbcc,
        (7, 2..=4) => Mnemonic::Trapcc,
        _ => Mnemonic::Scc,
    }
}

const fn line_6(op: u16) -> Mnemonic {
    match (op >> 8) & 0xF {
        0 => Mnemonic::Bra,
        1 => Mnemonic::Bsr,
        _ => Mnemonic::Bcc,
    }
}

const fn line_8(op: u16) -> Mnemonic {
    match opmode(op) {
        3 => Mnemonic::Divu,
        7 => Mnemonic::Divs,
        4 if register_mode(op) => Mnemonic::Sbcd,
        5 if register_mode(op) => Mnemonic::Pack,
        6 if register_mode(op) => Mnemonic::Unpk,
        _ => Mnemonic::Or,
    }
}

/// Lines 9 and D: `SUB` and `ADD` with their address and extended forms.
const fn arithmetic(op: u16, plain: Mnemonic, address: Mnemonic, extended: Mnemonic) -> Mnemonic {
    match opmode(op) {
        3 | 7 => address,
        4..=6 if register_mode(op) => extended,
        _ => plain,
    }
}

const fn line_b(op: u16) -> Mnemonic {
    match opmode(op) {
        3 | 7 => Mnemonic::Cmpa,
        0..=2 => Mnemonic::Cmp,
        _ if mode(op) == 1 => Mnemonic::Cmpm,
        _ => Mnemonic::Eor,
    }
}

const fn line_c(op: u16) -> Mnemonic {
    let exchange = (opmode(op) == 5 && register_mode(op)) || (opmode(op) == 6 && mode(op) == 1);
    match opmode(op) {
        3 => Mnemonic::Mulu,
        7 => Mnemonic::Muls,
        4 if register_mode(op) => Mnemonic::Abcd,
        _ if exchange => Mnemonic::Exg,
        _ => Mnemonic::And,
    }
}

const fn line_e(op: u16) -> Mnemonic {
    if size(op) != 3 {
        return Mnemonic::ShiftRegister;
    }
    if op & 0x0800 == 0 {
        return Mnemonic::ShiftMemory;
    }
    match (op >> 8) & 7 {
        0 => Mnemonic::Bftst,
        1 => Mnemonic::Bfextu,
        2 => Mnemonic::Bfchg,
        3 => Mnemonic::Bfexts,
        4 => Mnemonic::Bfclr,
        5 => Mnemonic::Bfffo,
        6 => Mnemonic::Bfset,
        _ => Mnemonic::Bfins,
    }
}

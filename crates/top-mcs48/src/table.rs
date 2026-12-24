// SPDX-License-Identifier: MPL-2.0
//! Instruction decode table: mnemonic, operand form, length and cycle
//! count of each of the 256 opcodes. Encodings follow the bit patterns of
//! the manual's instruction pages (crate reference \[1] ch. 4).

/// Instruction names as the manual spells them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mnemonic {
    Add,
    Addc,
    Anl,
    Anld,
    Call,
    Clr,
    Cpl,
    Da,
    Dec,
    Dis,
    Djnz,
    En,
    Ent0,
    In,
    Inc,
    Ins,
    Jb,
    Jc,
    Jf0,
    Jf1,
    Jmp,
    Jmpp,
    Jnc,
    Jni,
    Jnt0,
    Jnt1,
    Jnz,
    Jt0,
    Jt1,
    Jtf,
    Jz,
    Mov,
    Movd,
    Movp,
    Movp3,
    Movx,
    Nop,
    Orl,
    Orld,
    Outl,
    Ret,
    Retr,
    Rl,
    Rlc,
    Rr,
    Rrc,
    Sel,
    Stop,
    Strt,
    Swap,
    Xch,
    Xchd,
    Xrl,
    /// No instruction is documented for this opcode on the 8048 (U-4199).
    Undefined,
}

impl Mnemonic {
    /// The name as the manual prints it; `"?"` for an undefined opcode.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Add => "ADD",
            Self::Addc => "ADDC",
            Self::Anl => "ANL",
            Self::Anld => "ANLD",
            Self::Call => "CALL",
            Self::Clr => "CLR",
            Self::Cpl => "CPL",
            Self::Da => "DA",
            Self::Dec => "DEC",
            Self::Dis => "DIS",
            Self::Djnz => "DJNZ",
            Self::En => "EN",
            Self::Ent0 => "ENT0",
            Self::In => "IN",
            Self::Inc => "INC",
            Self::Ins => "INS",
            Self::Jb => "JB",
            Self::Jc => "JC",
            Self::Jf0 => "JF0",
            Self::Jf1 => "JF1",
            Self::Jmp => "JMP",
            Self::Jmpp => "JMPP",
            Self::Jnc => "JNC",
            Self::Jni => "JNI",
            Self::Jnt0 => "JNT0",
            Self::Jnt1 => "JNT1",
            Self::Jnz => "JNZ",
            Self::Jt0 => "JT0",
            Self::Jt1 => "JT1",
            Self::Jtf => "JTF",
            Self::Jz => "JZ",
            Self::Mov => "MOV",
            Self::Movd => "MOVD",
            Self::Movp => "MOVP",
            Self::Movp3 => "MOVP3",
            Self::Movx => "MOVX",
            Self::Nop => "NOP",
            Self::Orl => "ORL",
            Self::Orld => "ORLD",
            Self::Outl => "OUTL",
            Self::Ret => "RET",
            Self::Retr => "RETR",
            Self::Rl => "RL",
            Self::Rlc => "RLC",
            Self::Rr => "RR",
            Self::Rrc => "RRC",
            Self::Sel => "SEL",
            Self::Stop => "STOP",
            Self::Strt => "STRT",
            Self::Swap => "SWAP",
            Self::Xch => "XCH",
            Self::Xchd => "XCHD",
            Self::Xrl => "XRL",
            Self::Undefined => "?",
        }
    }
}

/// Operand form of an opcode. The register or bit number, where there is
/// one, is carried in the variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operand {
    /// No operand.
    None,
    /// `A`.
    A,
    /// `A,Rr`.
    AReg(u8),
    /// `A,@Ri`.
    AInd(u8),
    /// `A,#n`.
    AImm,
    /// `Rr,A`.
    RegA(u8),
    /// `@Ri,A`.
    IndA(u8),
    /// `Rr,#n`.
    RegImm(u8),
    /// `@Ri,#n`.
    IndImm(u8),
    /// `Rr` alone (`INC`, `DEC`).
    Reg(u8),
    /// `@Ri` alone (`INC`).
    Ind(u8),
    /// `Rr,addr` (`DJNZ`).
    RegAddr(u8),
    /// An 8-bit address in the current page.
    Addr8,
    /// Bit number and an 8-bit address (`JBb`).
    BitAddr8(u8),
    /// An 11-bit address; the value is the high three bits.
    Addr11(u8),
    /// `A,T`.
    ATimer,
    /// `T,A`.
    TimerA,
    /// `A,PSW`.
    APsw,
    /// `PSW,A`.
    PswA,
    /// `A,BUS`.
    ABus,
    /// `BUS,A`.
    BusA,
    /// `BUS,#n`.
    BusImm,
    /// `A,Pp` with p = 1 or 2.
    APort(u8),
    /// `Pp,A` with p = 1 or 2.
    PortA(u8),
    /// `Pp,#n` with p = 1 or 2.
    PortImm(u8),
    /// `A,Pp` with p = 4 to 7 (expander).
    AExpander(u8),
    /// `Pp,A` with p = 4 to 7 (expander).
    ExpanderA(u8),
    /// `A,@A`.
    AAtA,
    /// `@A`.
    AtA,
    /// `C`.
    Carry,
    /// `F0`.
    F0,
    /// `F1`.
    F1,
    /// `I` (external interrupt).
    I,
    /// `TCNTI` (timer/counter interrupt).
    Tcnti,
    /// `T` (`STRT T`).
    Timer,
    /// `CNT` (`STRT CNT`).
    Counter,
    /// `TCNT` (`STOP TCNT`).
    Tcnt,
    /// `CLK` (`ENT0 CLK`).
    Clk,
    /// `RB0` or `RB1`.
    RegisterBank(u8),
    /// `MB0` or `MB1`.
    MemoryBank(u8),
}

/// One row of the decode table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub mnemonic: Mnemonic,
    pub operand: Operand,
    /// Instruction length in bytes: 1 or 2.
    pub bytes: u8,
    /// Machine cycles: 1 or 2.
    pub cycles: u8,
}

impl Entry {
    const fn new(mnemonic: Mnemonic, operand: Operand, bytes: u8, cycles: u8) -> Self {
        Self {
            mnemonic,
            operand,
            bytes,
            cycles,
        }
    }

    /// Whether the manual documents an instruction for this opcode.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        !matches!(self.mnemonic, Mnemonic::Undefined)
    }
}

const UNDEFINED: Entry = Entry::new(Mnemonic::Undefined, Operand::None, 1, 1);

/// Decodes one opcode.
///
/// The low nibble selects the instruction group and the high nibble the
/// instruction inside it, as in the manual's opcode chart.
#[must_use]
#[allow(clippy::too_many_lines)]
pub const fn decode(opcode: u8) -> Entry {
    use Mnemonic as M;
    use Operand as O;

    let high = opcode >> 4;
    let low = opcode & 0x0f;
    let r = opcode & 0x07;
    let i = opcode & 0x01;

    match low {
        // x0 and x1: indirect forms, MOVX, and NOP at 00.
        0x0 | 0x1 => match high {
            0x0 => {
                if opcode == 0x00 {
                    Entry::new(M::Nop, O::None, 1, 1)
                } else {
                    UNDEFINED
                }
            }
            0x1 => Entry::new(M::Inc, O::Ind(i), 1, 1),
            0x2 => Entry::new(M::Xch, O::AInd(i), 1, 1),
            0x3 => Entry::new(M::Xchd, O::AInd(i), 1, 1),
            0x4 => Entry::new(M::Orl, O::AInd(i), 1, 1),
            0x5 => Entry::new(M::Anl, O::AInd(i), 1, 1),
            0x6 => Entry::new(M::Add, O::AInd(i), 1, 1),
            0x7 => Entry::new(M::Addc, O::AInd(i), 1, 1),
            0x8 => Entry::new(M::Movx, O::AInd(i), 1, 2),
            0x9 => Entry::new(M::Movx, O::IndA(i), 1, 2),
            0xa => Entry::new(M::Mov, O::IndA(i), 1, 1),
            0xb => Entry::new(M::Mov, O::IndImm(i), 2, 2),
            0xd => Entry::new(M::Xrl, O::AInd(i), 1, 1),
            0xf => Entry::new(M::Mov, O::AInd(i), 1, 1),
            _ => UNDEFINED,
        },
        // x2: bit tests on odd rows, timer moves and OUTL BUS on even rows.
        0x2 => match high {
            0x0 => Entry::new(M::Outl, O::BusA, 1, 2),
            0x4 => Entry::new(M::Mov, O::ATimer, 1, 1),
            0x6 => Entry::new(M::Mov, O::TimerA, 1, 1),
            0x1 | 0x3 | 0x5 | 0x7 | 0x9 | 0xb | 0xd | 0xf => {
                Entry::new(M::Jb, O::BitAddr8(high >> 1), 2, 2)
            }
            _ => UNDEFINED,
        },
        // x3: immediates, returns and table reads.
        0x3 => match high {
            0x0 => Entry::new(M::Add, O::AImm, 2, 2),
            0x1 => Entry::new(M::Addc, O::AImm, 2, 2),
            0x2 => Entry::new(M::Mov, O::AImm, 2, 2),
            0x4 => Entry::new(M::Orl, O::AImm, 2, 2),
            0x5 => Entry::new(M::Anl, O::AImm, 2, 2),
            0x8 => Entry::new(M::Ret, O::None, 1, 2),
            0x9 => Entry::new(M::Retr, O::None, 1, 2),
            0xa => Entry::new(M::Movp, O::AAtA, 1, 2),
            0xb => Entry::new(M::Jmpp, O::AtA, 1, 2),
            0xd => Entry::new(M::Xrl, O::AImm, 2, 2),
            0xe => Entry::new(M::Movp3, O::AAtA, 1, 2),
            _ => UNDEFINED,
        },
        // x4: JMP on even rows, CALL on odd rows; bits 7-5 are address
        // bits 10-8.
        0x4 => {
            if high & 1 == 0 {
                Entry::new(M::Jmp, O::Addr11(high >> 1), 2, 2)
            } else {
                Entry::new(M::Call, O::Addr11(high >> 1), 2, 2)
            }
        }
        // x5: one-cycle control instructions.
        0x5 => match high {
            0x0 => Entry::new(M::En, O::I, 1, 1),
            0x1 => Entry::new(M::Dis, O::I, 1, 1),
            0x2 => Entry::new(M::En, O::Tcnti, 1, 1),
            0x3 => Entry::new(M::Dis, O::Tcnti, 1, 1),
            0x4 => Entry::new(M::Strt, O::Counter, 1, 1),
            0x5 => Entry::new(M::Strt, O::Timer, 1, 1),
            0x6 => Entry::new(M::Stop, O::Tcnt, 1, 1),
            0x7 => Entry::new(M::Ent0, O::Clk, 1, 1),
            0x8 => Entry::new(M::Clr, O::F0, 1, 1),
            0x9 => Entry::new(M::Cpl, O::F0, 1, 1),
            0xa => Entry::new(M::Clr, O::F1, 1, 1),
            0xb => Entry::new(M::Cpl, O::F1, 1, 1),
            0xc => Entry::new(M::Sel, O::RegisterBank(0), 1, 1),
            0xd => Entry::new(M::Sel, O::RegisterBank(1), 1, 1),
            0xe => Entry::new(M::Sel, O::MemoryBank(0), 1, 1),
            _ => Entry::new(M::Sel, O::MemoryBank(1), 1, 1),
        },
        // x6: conditional jumps.
        0x6 => match high {
            0x1 => Entry::new(M::Jtf, O::Addr8, 2, 2),
            0x2 => Entry::new(M::Jnt0, O::Addr8, 2, 2),
            0x3 => Entry::new(M::Jt0, O::Addr8, 2, 2),
            0x4 => Entry::new(M::Jnt1, O::Addr8, 2, 2),
            0x5 => Entry::new(M::Jt1, O::Addr8, 2, 2),
            0x7 => Entry::new(M::Jf1, O::Addr8, 2, 2),
            0x8 => Entry::new(M::Jni, O::Addr8, 2, 2),
            0x9 => Entry::new(M::Jnz, O::Addr8, 2, 2),
            0xb => Entry::new(M::Jf0, O::Addr8, 2, 2),
            0xc => Entry::new(M::Jz, O::Addr8, 2, 2),
            0xe => Entry::new(M::Jnc, O::Addr8, 2, 2),
            0xf => Entry::new(M::Jc, O::Addr8, 2, 2),
            _ => UNDEFINED,
        },
        // x7: accumulator and flag instructions.
        0x7 => match high {
            0x0 => Entry::new(M::Dec, O::A, 1, 1),
            0x1 => Entry::new(M::Inc, O::A, 1, 1),
            0x2 => Entry::new(M::Clr, O::A, 1, 1),
            0x3 => Entry::new(M::Cpl, O::A, 1, 1),
            0x4 => Entry::new(M::Swap, O::A, 1, 1),
            0x5 => Entry::new(M::Da, O::A, 1, 1),
            0x6 => Entry::new(M::Rrc, O::A, 1, 1),
            0x7 => Entry::new(M::Rr, O::A, 1, 1),
            0x9 => Entry::new(M::Clr, O::Carry, 1, 1),
            0xa => Entry::new(M::Cpl, O::Carry, 1, 1),
            0xc => Entry::new(M::Mov, O::APsw, 1, 1),
            0xd => Entry::new(M::Mov, O::PswA, 1, 1),
            0xe => Entry::new(M::Rl, O::A, 1, 1),
            0xf => Entry::new(M::Rlc, O::A, 1, 1),
            _ => UNDEFINED,
        },
        // x8-xF: register forms, except rows 0, 3, 8 and 9 (ports).
        _ => match high {
            0x0 => match low {
                0x8 => Entry::new(M::Ins, O::ABus, 1, 2),
                0x9 => Entry::new(M::In, O::APort(1), 1, 2),
                0xa => Entry::new(M::In, O::APort(2), 1, 2),
                0xb => UNDEFINED,
                _ => Entry::new(M::Movd, O::AExpander(low - 8), 1, 2),
            },
            0x1 => Entry::new(M::Inc, O::Reg(r), 1, 1),
            0x2 => Entry::new(M::Xch, O::AReg(r), 1, 1),
            0x3 => match low {
                0x9 => Entry::new(M::Outl, O::PortA(1), 1, 2),
                0xa => Entry::new(M::Outl, O::PortA(2), 1, 2),
                0x8 | 0xb => UNDEFINED,
                _ => Entry::new(M::Movd, O::ExpanderA(low - 8), 1, 2),
            },
            0x4 => Entry::new(M::Orl, O::AReg(r), 1, 1),
            0x5 => Entry::new(M::Anl, O::AReg(r), 1, 1),
            0x6 => Entry::new(M::Add, O::AReg(r), 1, 1),
            0x7 => Entry::new(M::Addc, O::AReg(r), 1, 1),
            0x8 => match low {
                0x8 => Entry::new(M::Orl, O::BusImm, 2, 2),
                0x9 => Entry::new(M::Orl, O::PortImm(1), 2, 2),
                0xa => Entry::new(M::Orl, O::PortImm(2), 2, 2),
                0xb => UNDEFINED,
                _ => Entry::new(M::Orld, O::ExpanderA(low - 8), 1, 2),
            },
            0x9 => match low {
                0x8 => Entry::new(M::Anl, O::BusImm, 2, 2),
                0x9 => Entry::new(M::Anl, O::PortImm(1), 2, 2),
                0xa => Entry::new(M::Anl, O::PortImm(2), 2, 2),
                0xb => UNDEFINED,
                _ => Entry::new(M::Anld, O::ExpanderA(low - 8), 1, 2),
            },
            0xa => Entry::new(M::Mov, O::RegA(r), 1, 1),
            0xb => Entry::new(M::Mov, O::RegImm(r), 2, 2),
            0xc => Entry::new(M::Dec, O::Reg(r), 1, 1),
            0xd => Entry::new(M::Xrl, O::AReg(r), 1, 1),
            0xe => Entry::new(M::Djnz, O::RegAddr(r), 2, 2),
            _ => Entry::new(M::Mov, O::AReg(r), 1, 1),
        },
    }
}

/// The decode table, one entry per opcode.
pub const TABLE: [Entry; 256] = {
    let mut table = [UNDEFINED; 256];
    let mut opcode: u8 = 0;
    loop {
        table[opcode as usize] = decode(opcode);
        if opcode == 0xff {
            break;
        }
        opcode += 1;
    }
    table
};

/// The number of opcodes without a documented instruction (crate note 12).
pub const UNDEFINED_COUNT: usize = {
    let mut count = 0;
    let mut index = 0;
    while index < 256 {
        if !TABLE[index].is_defined() {
            count += 1;
        }
        index += 1;
    }
    count
};

// The manual documents 230 of the 256 codes on the 8048.
const _: () = assert!(UNDEFINED_COUNT == 26);

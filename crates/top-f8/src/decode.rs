// SPDX-License-Identifier: MPL-2.0
//! Opcode decode (crate header §3). One byte selects the instruction; the low
//! bits of several rows carry a scratchpad selector, a constant, a branch
//! mask or a port number.

/// Scratchpad operand of the `r` rows (§3.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Reg {
    /// Scratchpad byte 0 to 15 named by the instruction. Codes 0 to 11 come
    /// from the `r` field; 12 to 15 (K and Q) only from the fixed-register
    /// instructions `00`–`07`.
    Direct(u8),
    /// Code 12 (`S`): the byte ISAR points at.
    Isar,
    /// Code 13 (`I`): the same, then the low three bits of ISAR increment.
    IsarInc,
    /// Code 14 (`D`): the same, then the low three bits of ISAR decrement.
    IsarDec,
}

/// A decoded instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Op {
    /// `LR A,r`, and `LR A,KU|KL|QU|QL` as direct bytes 12 to 15.
    LoadA(Reg),
    /// `LR r,A`, and `LR KU|KL|QU|QL,A`.
    StoreA(Reg),
    /// `LR K,P`: K takes PC1.
    LrKP,
    /// `LR P,K`: PC1 takes K.
    LrPK,
    /// `LR A,IS`.
    LrAIs,
    /// `LR IS,A`.
    LrIsA,
    /// `PK`: PC1 takes PC0, PC0 takes K.
    Pk,
    /// `LR P0,Q`: PC0 takes Q.
    LrP0Q,
    /// `LR Q,DC`.
    LrQDc,
    /// `LR DC,Q`.
    LrDcQ,
    /// `LR DC,H`.
    LrDcH,
    /// `LR H,DC`.
    LrHDc,
    /// `SR 1`.
    Sr1,
    /// `SL 1`.
    Sl1,
    /// `SR 4`.
    Sr4,
    /// `SL 4`.
    Sl4,
    /// `LM`: A takes the byte at DC0; DC0 increments.
    Lm,
    /// `ST`: the byte at DC0 takes A; DC0 increments.
    St,
    /// `COM`.
    Com,
    /// `LNK`: A plus the carry bit.
    Lnk,
    /// `DI`.
    Di,
    /// `EI`.
    Ei,
    /// `POP`: PC0 takes PC1.
    Pop,
    /// `LR W,J`.
    LrWJ,
    /// `LR J,W`.
    LrJW,
    /// `INC`.
    Inc,
    /// `LI ii`.
    Li,
    /// `NI ii`.
    Ni,
    /// `OI ii`.
    Oi,
    /// `XI ii`.
    Xi,
    /// `AI ii`.
    Ai,
    /// `CI ii`.
    Ci,
    /// `IN pp`.
    In,
    /// `OUT pp`.
    Out,
    /// `PI aaaa`: call. A is overwritten with the high address byte.
    Pi,
    /// `JMP aaaa`. A is overwritten with the high address byte.
    Jmp,
    /// `DCI aaaa`.
    Dci,
    /// `NOP`.
    Nop,
    /// `XDC`.
    Xdc,
    /// `DS r`.
    Ds(Reg),
    /// `LISU n`.
    Lisu(u8),
    /// `LISL n`.
    Lisl(u8),
    /// `LIS n`.
    Lis(u8),
    /// `BT t,d`: branch when any status bit selected by the three-bit mask is set.
    Bt(u8),
    /// `AM`.
    Am,
    /// `AMD`.
    Amd,
    /// `NM`.
    Nm,
    /// `OM`.
    Om,
    /// `XM`.
    Xm,
    /// `CM`.
    Cm,
    /// `ADC`: DC0 plus A as a signed byte.
    Adc,
    /// `BR7 d`: branch unless the low three bits of ISAR are 7.
    Br7,
    /// `BF t,d`: branch when no status bit selected by the four-bit mask is set.
    Bf(u8),
    /// `INS p`. Ports 0 and 1 are inside the CPU.
    Ins(u8),
    /// `OUTS p`. Ports 0 and 1 are inside the CPU.
    Outs(u8),
    /// `AS r`.
    As(Reg),
    /// `ASD r`.
    Asd(Reg),
    /// `XS r`.
    Xs(Reg),
    /// `NS r`.
    Ns(Reg),
    /// No instruction is documented for this code (§3.4, U-4060).
    Undefined,
}

impl Op {
    /// Instruction length in bytes.
    #[must_use]
    pub const fn length(self) -> u8 {
        match self {
            Self::Pi | Self::Jmp | Self::Dci => 3,
            Self::Li
            | Self::Ni
            | Self::Oi
            | Self::Xi
            | Self::Ai
            | Self::Ci
            | Self::In
            | Self::Out
            | Self::Bt(_)
            | Self::Br7
            | Self::Bf(_) => 2,
            _ => 1,
        }
    }

    /// True for the privileged instructions: no interrupt request is
    /// acknowledged at the end of one of them, so the instruction that follows
    /// always runs (§6.2). `OUTS 0` and `OUTS 1` are not privileged.
    #[must_use]
    pub const fn defers_interrupt(self) -> bool {
        matches!(
            self,
            Self::Pk
                | Self::Pi
                | Self::Pop
                | Self::Jmp
                | Self::Out
                | Self::Outs(2..=15)
                | Self::Ei
                | Self::LrWJ
        )
    }
}

const fn reg(code: u8) -> Option<Reg> {
    match code & 0x0f {
        12 => Some(Reg::Isar),
        13 => Some(Reg::IsarInc),
        14 => Some(Reg::IsarDec),
        15 => None,
        direct => Some(Reg::Direct(direct)),
    }
}

const fn with_reg(code: u8, row: u8) -> Op {
    let Some(reg) = reg(code) else {
        return Op::Undefined;
    };
    match row {
        0x30 => Op::Ds(reg),
        0x40 => Op::LoadA(reg),
        0x50 => Op::StoreA(reg),
        0xc0 => Op::As(reg),
        0xd0 => Op::Asd(reg),
        0xe0 => Op::Xs(reg),
        _ => Op::Ns(reg),
    }
}

const fn control(opcode: u8) -> Op {
    match opcode {
        0x08 => Op::LrKP,
        0x09 => Op::LrPK,
        0x0a => Op::LrAIs,
        0x0b => Op::LrIsA,
        0x0c => Op::Pk,
        0x0d => Op::LrP0Q,
        0x0e => Op::LrQDc,
        0x0f => Op::LrDcQ,
        0x10 => Op::LrDcH,
        0x11 => Op::LrHDc,
        0x12 => Op::Sr1,
        0x13 => Op::Sl1,
        0x14 => Op::Sr4,
        0x15 => Op::Sl4,
        0x16 => Op::Lm,
        0x17 => Op::St,
        0x18 => Op::Com,
        0x19 => Op::Lnk,
        0x1a => Op::Di,
        0x1b => Op::Ei,
        0x1c => Op::Pop,
        0x1d => Op::LrWJ,
        0x1e => Op::LrJW,
        0x1f => Op::Inc,
        0x20 => Op::Li,
        0x21 => Op::Ni,
        0x22 => Op::Oi,
        0x23 => Op::Xi,
        0x24 => Op::Ai,
        0x25 => Op::Ci,
        0x26 => Op::In,
        0x27 => Op::Out,
        0x28 => Op::Pi,
        0x29 => Op::Jmp,
        0x2a => Op::Dci,
        0x2b => Op::Nop,
        0x2c => Op::Xdc,
        _ => Op::Undefined,
    }
}

const fn memory(opcode: u8) -> Op {
    match opcode {
        0x88 => Op::Am,
        0x89 => Op::Amd,
        0x8a => Op::Nm,
        0x8b => Op::Om,
        0x8c => Op::Xm,
        0x8d => Op::Cm,
        0x8e => Op::Adc,
        _ => Op::Br7,
    }
}

/// Decodes one opcode byte.
#[must_use]
pub const fn decode(opcode: u8) -> Op {
    let low = opcode & 0x0f;
    match opcode {
        0x00..=0x03 => Op::LoadA(Reg::Direct(12 + opcode)),
        0x04..=0x07 => Op::StoreA(Reg::Direct(8 + opcode)),
        0x08..=0x2f => control(opcode),
        0x30..=0x5f | 0xc0..=0xff => with_reg(low, opcode & 0xf0),
        0x60..=0x67 => Op::Lisu(opcode & 7),
        0x68..=0x6f => Op::Lisl(opcode & 7),
        0x70..=0x7f => Op::Lis(low),
        0x80..=0x87 => Op::Bt(opcode & 7),
        0x88..=0x8f => memory(opcode),
        0x90..=0x9f => Op::Bf(low),
        // Ports 2 and 3 have no documented short instruction (U-4060).
        0xa2 | 0xa3 | 0xb2 | 0xb3 => Op::Undefined,
        0xa0..=0xaf => Op::Ins(low),
        0xb0..=0xbf => Op::Outs(low),
    }
}

/// The decode of every opcode byte, indexed by the byte.
pub static DECODE: [Op; 256] = {
    let mut table = [Op::Undefined; 256];
    let mut opcode: u8 = 0;
    loop {
        table[opcode as usize] = decode(opcode);
        if opcode == u8::MAX {
            break;
        }
        opcode += 1;
    }
    table
};

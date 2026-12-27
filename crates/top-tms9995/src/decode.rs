// SPDX-License-Identifier: MPL-2.0
//! Opcode partition from TI §4.5. Fixed instructions include all reserved
//! bits in the match. In particular 0320 is a macro, as is 0341.

use crate::Width;

/// Decoded mnemonic. The low fields of the instruction word select
/// operands, counts and displacements. Branch conditions share one format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    Mid,
    Lst,
    Lwp,
    Divs,
    Mpys,
    Li,
    Ai,
    Andi,
    Ori,
    Ci,
    Stwp,
    Stst,
    Lwpi,
    Limi,
    Idle,
    Rset,
    Rtwp,
    Ckon,
    Ckof,
    Lrex,
    Blwp,
    B,
    X,
    Clr,
    Neg,
    Inv,
    Inc,
    Inct,
    Dec,
    Dect,
    Bl,
    Swpb,
    Seto,
    Abs,
    Sra,
    Srl,
    Sla,
    Src,
    Jump,
    Sbo,
    Sbz,
    Tb,
    Coc,
    Czc,
    Xor,
    Xop,
    Ldcr,
    Stcr,
    Mpy,
    Div,
    Szc,
    Szcb,
    S,
    Sb,
    C,
    Cb,
    A,
    Ab,
    Mov,
    Movb,
    Soc,
    Socb,
}

/// Decode all 16 bits, including the MID holes in TI §4.5.15.
#[must_use]
pub const fn decode(word: u16) -> Op {
    match word {
        0x0080..=0x008f => Op::Lst,
        0x0090..=0x009f => Op::Lwp,
        0x0180..=0x01bf => Op::Divs,
        0x01c0..=0x01ff => Op::Mpys,
        0x0200..=0x020f => Op::Li,
        0x0220..=0x022f => Op::Ai,
        0x0240..=0x024f => Op::Andi,
        0x0260..=0x026f => Op::Ori,
        0x0280..=0x028f => Op::Ci,
        0x02a0..=0x02af => Op::Stwp,
        0x02c0..=0x02cf => Op::Stst,
        0x02e0 => Op::Lwpi,
        0x0300 => Op::Limi,
        0x0340 => Op::Idle,
        0x0360 => Op::Rset,
        0x0380 => Op::Rtwp,
        0x03a0 => Op::Ckon,
        0x03c0 => Op::Ckof,
        0x03e0 => Op::Lrex,
        0x0400..=0x043f => Op::Blwp,
        0x0440..=0x047f => Op::B,
        0x0480..=0x04bf => Op::X,
        0x04c0..=0x04ff => Op::Clr,
        0x0500..=0x053f => Op::Neg,
        0x0540..=0x057f => Op::Inv,
        0x0580..=0x05bf => Op::Inc,
        0x05c0..=0x05ff => Op::Inct,
        0x0600..=0x063f => Op::Dec,
        0x0640..=0x067f => Op::Dect,
        0x0680..=0x06bf => Op::Bl,
        0x06c0..=0x06ff => Op::Swpb,
        0x0700..=0x073f => Op::Seto,
        0x0740..=0x077f => Op::Abs,
        0x0800..=0x08ff => Op::Sra,
        0x0900..=0x09ff => Op::Srl,
        0x0a00..=0x0aff => Op::Sla,
        0x0b00..=0x0bff => Op::Src,
        0x1000..=0x1cff => Op::Jump,
        0x1d00..=0x1dff => Op::Sbo,
        0x1e00..=0x1eff => Op::Sbz,
        0x1f00..=0x1fff => Op::Tb,
        0x2000..=0x23ff => Op::Coc,
        0x2400..=0x27ff => Op::Czc,
        0x2800..=0x2bff => Op::Xor,
        0x2c00..=0x2fff => Op::Xop,
        0x3000..=0x33ff => Op::Ldcr,
        0x3400..=0x37ff => Op::Stcr,
        0x3800..=0x3bff => Op::Mpy,
        0x3c00..=0x3fff => Op::Div,
        0x4000..=0x4fff => Op::Szc,
        0x5000..=0x5fff => Op::Szcb,
        0x6000..=0x6fff => Op::S,
        0x7000..=0x7fff => Op::Sb,
        0x8000..=0x8fff => Op::C,
        0x9000..=0x9fff => Op::Cb,
        0xa000..=0xafff => Op::A,
        0xb000..=0xbfff => Op::Ab,
        0xc000..=0xcfff => Op::Mov,
        0xd000..=0xdfff => Op::Movb,
        0xe000..=0xefff => Op::Soc,
        0xf000..=0xffff => Op::Socb,
        _ => Op::Mid,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Instruction {
    pub word: u16,
    pub op: Op,
}

impl Instruction {
    pub fn new(word: u16) -> Self {
        Self {
            word,
            op: decode(word),
        }
    }

    pub fn field(self) -> u16 {
        (self.word >> 6) & 15
    }

    pub fn count(self) -> u16 {
        match self.field() {
            0 => 16,
            n => n,
        }
    }

    pub fn displacement(self) -> i16 {
        i16::from(i8::from_ne_bytes([self.word.to_le_bytes()[0]]))
    }

    pub fn width(self) -> Width {
        match self.op {
            Op::Ldcr | Op::Stcr if self.count() <= 8 => Width::Byte,
            Op::Szcb | Op::Sb | Op::Cb | Op::Ab | Op::Movb | Op::Socb => Width::Byte,
            _ => Width::Word,
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! First-byte decode table (crate header, quirk 5).
//!
//! The mnemonics are the data sheets' list \[1]\[3]\[6]. The byte values
//! and the operand layouts are the homebrew notes \[2], `single-source`.
//! Nothing here is a manufacturer encoding table: the SM8500 series
//! instruction manual was not found. What the notes leave open is filled
//! from \[5], `single-source (MAME)`.

/// An instruction name from the data book \[1], plus two markers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Mnemonic {
    Clr,
    Neg,
    Com,
    Rr,
    Rl,
    Rrc,
    Rlc,
    Srl,
    Inc,
    Dec,
    Sra,
    Sll,
    Da,
    Swap,
    Push,
    Pop,
    Cmp,
    Add,
    Sub,
    Adc,
    Sbc,
    And,
    Or,
    Xor,
    Cmpw,
    Addw,
    Subw,
    Adcw,
    Sbcw,
    Andw,
    Orw,
    Xorw,
    Incw,
    Decw,
    Pushw,
    Popw,
    Mov,
    Movw,
    Movm,
    Mult,
    Div,
    Exts,
    Btst,
    Bclr,
    Bset,
    Bmov,
    Bbc,
    Bbs,
    Dbnz,
    Jmp,
    Br,
    Call,
    Cals,
    Ret,
    Iret,
    Stop,
    Halt,
    Clrc,
    Comc,
    Setc,
    Ei,
    Di,
    Nop,
    /// The second byte selects the instruction: one of [`UNARY`] for
    /// [`Shape::UnaryIndirect`]; BCMP, BAND, BOR or BXOR for
    /// [`Shape::BitFile`].
    Group,
    /// No instruction: the core takes the illegal-instruction trap.
    Illegal,
}

/// Where the operands of a form are, after the opcode byte.
///
/// `d` is a destination and `s` a source. A three-bit `r` field names
/// R0..R7. A three-bit pair field goes through [`pair_register`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Shape {
    /// No operand byte.
    Implied,
    /// One register-file address.
    File,
    /// One register-file pair address.
    FilePair,
    /// One byte `--dddsss`: two general registers.
    RegReg,
    /// One byte `ttrrrmmm`: register `r` and memory through register `m`
    /// in mode `t` (see [`Mode`]); a displacement byte follows in the
    /// indexed mode. `store` gives the direction.
    RegMemory { store: bool },
    /// As [`Shape::RegMemory`] with a register pair as the pointer and a
    /// two-byte displacement in the indexed mode.
    RegPairMemory { store: bool },
    /// Word move between a pair and memory through a pair (`3A`, `3B`).
    PairPairMemory { store: bool },
    /// One byte with two pair fields: destination, then source (`3C`).
    PairPair,
    /// One byte `00rrrbbb` and a displacement: a bit in `n(r)`, or at
    /// `FF00h + n` when the register field is zero.
    IndexBit,
    /// As [`Shape::IndexBit`], then a relative offset.
    IndexBitRelative,
    /// One byte `00rrrooo`: operation `o` of the opcode's half of
    /// [`UNARY`] on the memory register `r` points at.
    UnaryIndirect,
    /// One byte `oo---bbb`, then a file address: flag B and a file bit.
    BitFile,
    /// One byte `tt---mmm`, a displacement in the indexed mode, then an
    /// immediate: memory through register `m` and a constant.
    MemoryImm,
    /// One byte: `00---ppp` names a pair that holds the target;
    /// `01rrr---` and a 16-bit address name a word that holds it, at that
    /// address plus register `r` unless the field is zero.
    Indirect,
    /// Source file address, then destination file address.
    FileFile,
    /// Immediate byte, then destination file address.
    ImmFile,
    /// File address, then immediate byte.
    FileImm,
    /// Source pair address, then destination pair address.
    FilePairPair,
    /// Pair address, then a 16-bit immediate, high byte first.
    FilePairImm16,
    /// Source file address, then destination pair address.
    FileIntoPair,
    /// Immediate byte, then destination pair address.
    ImmIntoPair,
    /// File address, mask byte, then a file address or an immediate.
    Masked { immediate: bool },
    /// One immediate byte, written to PS0.
    Ps0Imm,
    /// Register in the opcode's low three bits, then a relative offset.
    RegRelative,
    /// Pair in the opcode's low three bits, then a 16-bit immediate.
    PairImm16,
    /// Bit in the opcode's low three bits, a file address, then a
    /// relative offset.
    FileBitRelative,
    /// Bit in the opcode's low three bits, then a file address.
    FileBit,
    /// Condition in the opcode's low four bits, then a 16-bit address,
    /// high byte first.
    ConditionAbsolute,
    /// Condition in the opcode's low four bits, then a relative offset.
    ConditionRelative,
    /// A 16-bit address, high byte first.
    Absolute,
    /// Register in the opcode's low three bits, then a file address.
    /// `store` writes the register to the file.
    RegFile { store: bool },
    /// Register in the opcode's low three bits, then an immediate.
    RegImm,
    /// Port in the opcode's low three bits, then an immediate.
    PortImm,
    /// The opcode's low four bits and one byte form `1nXXh`.
    ShortCall,
    /// The operand layout is not established (U-4422).
    Open,
}

/// The two-bit mode field of the memory forms \[2].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Mode {
    /// `@r` or `@rr`.
    Indirect = 0,
    /// `(r)+` or `(rr)+`.
    PostIncrement = 1,
    /// `n(r)` or `nn(rr)`.
    Indexed = 2,
    /// `-(r)` or `-(rr)`.
    PreDecrement = 3,
}

impl Mode {
    /// The mode in bits 7..6 of an operand byte.
    #[must_use]
    pub const fn from_operand(byte: u8) -> Self {
        match byte >> 6 {
            0 => Self::Indirect,
            1 => Self::PostIncrement,
            2 => Self::Indexed,
            _ => Self::PreDecrement,
        }
    }
}

/// How far the documents support an entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Evidence {
    /// Opcode and operand layout from the notes \[2], `single-source`.
    Notes,
    /// The notes leave it unfinished; layout from \[5],
    /// `single-source (MAME)`.
    Reference,
    /// No source establishes it (U-4422).
    Open,
    /// No source lists an instruction for this byte.
    Unassigned,
}

/// One row of the table.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Entry {
    pub mnemonic: Mnemonic,
    pub shape: Shape,
    /// Bytes including the opcode and excluding a mode-dependent
    /// displacement. Zero when the layout is not established.
    pub length: u8,
    pub evidence: Evidence,
}

/// The eight byte operations that share operand shapes, in opcode order.
pub const ALU: [Mnemonic; 8] = [
    Mnemonic::Cmp,
    Mnemonic::Add,
    Mnemonic::Sub,
    Mnemonic::Adc,
    Mnemonic::Sbc,
    Mnemonic::And,
    Mnemonic::Or,
    Mnemonic::Xor,
];

/// The word operations of rows `60..6F`, in opcode order.
pub const ALU_WORD: [Mnemonic; 8] = [
    Mnemonic::Cmpw,
    Mnemonic::Addw,
    Mnemonic::Subw,
    Mnemonic::Adcw,
    Mnemonic::Sbcw,
    Mnemonic::Andw,
    Mnemonic::Orw,
    Mnemonic::Xorw,
];

/// The one-operand operations of row `00..0F`, in opcode order.
pub const UNARY: [Mnemonic; 16] = [
    Mnemonic::Clr,
    Mnemonic::Neg,
    Mnemonic::Com,
    Mnemonic::Rr,
    Mnemonic::Rl,
    Mnemonic::Rrc,
    Mnemonic::Rlc,
    Mnemonic::Srl,
    Mnemonic::Inc,
    Mnemonic::Dec,
    Mnemonic::Sra,
    Mnemonic::Sll,
    Mnemonic::Da,
    Mnemonic::Swap,
    Mnemonic::Push,
    Mnemonic::Pop,
];

/// The general register a three-bit pair field names \[2].
///
/// Bits 2..1 give RR0, RR2, RR4 or RR6 and bit 0 adds eight, so the codes
/// 0..7 name RR0, RR8, RR2, RR10, RR4, RR12, RR6, RR14. The result is the
/// number of the pair's first register.
#[must_use]
pub const fn pair_register(code: u8) -> u8 {
    (code & 6) | ((code & 1) << 3)
}

const fn row(mnemonic: Mnemonic, shape: Shape, length: u8) -> Entry {
    Entry {
        mnemonic,
        shape,
        length,
        evidence: Evidence::Notes,
    }
}

const fn reference(mnemonic: Mnemonic, shape: Shape, length: u8) -> Entry {
    Entry {
        mnemonic,
        shape,
        length,
        evidence: Evidence::Reference,
    }
}

const fn open(mnemonic: Mnemonic, shape: Shape, length: u8) -> Entry {
    Entry {
        mnemonic,
        shape,
        length,
        evidence: Evidence::Open,
    }
}

const ILLEGAL: Entry = Entry {
    mnemonic: Mnemonic::Illegal,
    shape: Shape::Implied,
    length: 1,
    evidence: Evidence::Unassigned,
};

/// The entry for a first byte.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one arm per row of the opcode map keeps it comparable with the notes"
)]
pub const fn entry(opcode: u8) -> Entry {
    use Mnemonic as M;
    use Shape as S;
    let low3 = (opcode & 7) as usize;
    match opcode {
        0x00..=0x0f => row(UNARY[(opcode & 15) as usize], S::File, 2),
        0x10..=0x17 => row(ALU[low3], S::RegReg, 2),
        0x18 => row(M::Incw, S::FilePair, 2),
        0x19 => row(M::Decw, S::FilePair, 2),
        0x1a | 0x1b => reference(M::Group, S::UnaryIndirect, 2),
        0x1c => row(M::Bclr, S::IndexBit, 3),
        0x1d => row(M::Bset, S::IndexBit, 3),
        0x1e => row(M::Pushw, S::FilePair, 2),
        0x1f => row(M::Popw, S::FilePair, 2),
        0x20..=0x27 => row(ALU[low3], S::RegMemory { store: false }, 2),
        0x28 => row(M::Mov, S::RegMemory { store: false }, 2),
        0x29 => row(M::Mov, S::RegMemory { store: true }, 2),
        0x2a => reference(M::Bbc, S::IndexBitRelative, 4),
        0x2b => reference(M::Bbs, S::IndexBitRelative, 4),
        0x2c => row(M::Exts, S::FilePair, 2),
        // The notes print an unexplained name for 2D and 3D.
        0x2d | 0x3d => open(M::Group, S::Open, 2),
        0x2e => row(M::Mov, S::Ps0Imm, 2),
        0x2f => row(M::Btst, S::FileImm, 3),
        0x30..=0x37 => row(ALU[low3], S::RegPairMemory { store: false }, 2),
        0x38 => row(M::Mov, S::RegPairMemory { store: false }, 2),
        0x39 => row(M::Mov, S::RegPairMemory { store: true }, 2),
        0x3a => row(M::Movw, S::PairPairMemory { store: false }, 2),
        0x3b => row(M::Movw, S::PairPairMemory { store: true }, 2),
        0x3c => row(M::Movw, S::PairPair, 2),
        0x3e => reference(M::Jmp, S::Indirect, 2),
        0x3f => reference(M::Call, S::Indirect, 2),
        0x40..=0x47 => row(ALU[low3], S::FileFile, 3),
        0x48 => row(M::Mov, S::FileFile, 3),
        0x49 => row(M::Call, S::Absolute, 3),
        0x4a => row(M::Movw, S::FilePairPair, 3),
        0x4b => row(M::Movw, S::FilePairImm16, 4),
        0x4c => row(M::Mult, S::FileIntoPair, 3),
        0x4d => row(M::Mult, S::ImmIntoPair, 3),
        0x4e => reference(M::Bmov, S::BitFile, 3),
        0x4f => reference(M::Group, S::BitFile, 3),
        0x50..=0x57 => row(ALU[low3], S::ImmFile, 3),
        0x58 => row(M::Mov, S::ImmFile, 3),
        0x5a => reference(M::Cmp, S::MemoryImm, 3),
        0x5b => reference(M::Mov, S::MemoryImm, 3),
        0x5c => row(M::Div, S::FilePairPair, 3),
        0x5d => row(M::Div, S::ImmIntoPair, 3),
        0x5e => row(M::Movm, S::Masked { immediate: false }, 4),
        0x5f => row(M::Movm, S::Masked { immediate: true }, 4),
        0x60..=0x67 => row(ALU_WORD[low3], S::FilePairPair, 3),
        // The notes name the register byte inconsistently in this row.
        0x68..=0x6f => reference(ALU_WORD[low3], S::FilePairImm16, 4),
        0x70..=0x77 => row(M::Dbnz, S::RegRelative, 2),
        0x78..=0x7f => row(M::Movw, S::PairImm16, 3),
        0x80..=0x87 => reference(M::Bbc, S::FileBitRelative, 3),
        0x88..=0x8f => reference(M::Bbs, S::FileBitRelative, 3),
        0x90..=0x9f => row(M::Jmp, S::ConditionAbsolute, 3),
        0xa0..=0xa7 => row(M::Bclr, S::FileBit, 2),
        // The notes print A8 and A9 as BCLR with bits 8 and 9.
        0xa8 | 0xa9 => reference(M::Bset, S::FileBit, 2),
        0xaa..=0xaf => row(M::Bset, S::FileBit, 2),
        0xb0..=0xb7 => row(M::Mov, S::RegFile { store: false }, 2),
        0xb8..=0xbf => row(M::Mov, S::RegFile { store: true }, 2),
        0xc0..=0xc7 => row(M::Mov, S::RegImm, 2),
        0xc8..=0xcf => row(M::Mov, S::PortImm, 2),
        0xd0..=0xdf => row(M::Br, S::ConditionRelative, 2),
        0xe0..=0xef => row(M::Cals, S::ShortCall, 2),
        0xf0 => row(M::Stop, S::Implied, 1),
        0xf1 => row(M::Halt, S::Implied, 1),
        0xf8 => row(M::Ret, S::Implied, 1),
        0xf9 => row(M::Iret, S::Implied, 1),
        0xfa => row(M::Clrc, S::Implied, 1),
        0xfb => row(M::Comc, S::Implied, 1),
        0xfc => row(M::Setc, S::Implied, 1),
        0xfd => row(M::Ei, S::Implied, 1),
        0xfe => row(M::Di, S::Implied, 1),
        0xff => row(M::Nop, S::Implied, 1),
        0x59 | 0xf2..=0xf7 => ILLEGAL,
    }
}

/// Every first byte, indexed by its value.
pub const TABLE: [Entry; 256] = {
    let mut table = [ILLEGAL; 256];
    let mut opcode: u8 = 0;
    loop {
        table[opcode as usize] = entry(opcode);
        if opcode == u8::MAX {
            break;
        }
        opcode += 1;
    }
    table
};

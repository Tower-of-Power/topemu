// SPDX-License-Identifier: MPL-2.0
//! Instruction fields and decode tables. The vector rows with a name in
//! \[5], the vector loads, stores and moves are `doc-verified` \[5]; the
//! scalar rows follow the MIPS encodings that \[5] refers to, less the
//! instructions it lists as missing. The other names are those of \[2].
//!
//! Encodings follow the MIPS layout: bits 31..26 select the primary row.
//! Row 18 is the vector unit: with bit 25 set the word is a vector
//! computation selected by bits 5..0, otherwise a register move selected by
//! bits 25..21. Rows 50 and 58 are the vector loads and stores, selected by
//! bits 15..11.

use self::VectorOp as V;

/// Vector computation, bits 5..0 of a row-18 word with bit 25 set.
///
/// `Rsvd` covers the opcodes without a name of their own, which all behave
/// alike (quirk 5 of the crate header).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum VectorOp {
    Rsvd,
    Vmulf,
    Vmulu,
    Vrndp,
    Vmulq,
    Vmudl,
    Vmudm,
    Vmudn,
    Vmudh,
    Vmacf,
    Vmacu,
    Vrndn,
    Vmacq,
    Vmadl,
    Vmadm,
    Vmadn,
    Vmadh,
    Vadd,
    Vsub,
    Vabs,
    Vaddc,
    Vsubc,
    Vsar,
    Vlt,
    Veq,
    Vne,
    Vge,
    Vcl,
    Vch,
    Vcr,
    Vmrg,
    Vand,
    Vnand,
    Vor,
    Vnor,
    Vxor,
    Vnxor,
    Vrcp,
    Vrcpl,
    Vrcph,
    Vmov,
    Vrsq,
    Vrsql,
    Vrsqh,
    /// No effect.
    Vnop,
    /// Opcode 63: no effect either.
    Vnull,
}

/// Vector load or store form, bits 15..11 of a row-50 or row-58 word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum LoadStore {
    Byte = 0,
    Short = 1,
    Long = 2,
    Double = 3,
    Quad = 4,
    Rest = 5,
    Packed = 6,
    UnsignedPacked = 7,
    Half = 8,
    Fourth = 9,
    Wrap = 10,
    Transpose = 11,
}

/// Decoded operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    /// No documented instruction; behaviour is U-5121.
    Rsvd,
    Sll,
    Srl,
    Sra,
    Sllv,
    Srlv,
    Srav,
    Jr,
    Jalr,
    Break,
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
    /// Move from an interface register.
    Mfc0,
    /// Move to an interface register.
    Mtc0,
    Mfc2,
    Cfc2,
    Mtc2,
    Ctc2,
    Vector(VectorOp),
    Lb,
    Lh,
    Lw,
    Lbu,
    Lhu,
    Lwu,
    Sb,
    Sh,
    Sw,
    Load(LoadStore),
    Store(LoadStore),
}

/// Bits 24..21 of a vector computation: the element selector.
#[must_use]
pub const fn element(word: u32) -> u32 {
    (word >> 21) & 15
}

/// Bits 10..7 of a vector move, load or store: the element (byte) index.
#[must_use]
pub const fn move_element(word: u32) -> u32 {
    (word >> 7) & 15
}

/// Bits 20..16: second vector source, or the vector of a load or store.
#[must_use]
pub const fn vt(word: u32) -> u32 {
    (word >> 16) & 31
}

/// Bits 15..11: first vector source.
#[must_use]
pub const fn vs(word: u32) -> u32 {
    (word >> 11) & 31
}

/// Bits 10..6: vector destination.
#[must_use]
pub const fn vd(word: u32) -> u32 {
    (word >> 6) & 31
}

/// Bits 6..0 of a vector load or store: a signed offset in units of the
/// form's element size.
#[must_use]
pub const fn offset(word: u32) -> i32 {
    ((word & 0x7f) ^ 0x40) as i32 - 0x40
}

#[rustfmt::skip]
const VECTOR: [VectorOp; 64] = [
    V::Vmulf, V::Vmulu, V::Vrndp, V::Vmulq, V::Vmudl, V::Vmudm, V::Vmudn, V::Vmudh,
    V::Vmacf, V::Vmacu, V::Vrndn, V::Vmacq, V::Vmadl, V::Vmadm, V::Vmadn, V::Vmadh,
    V::Vadd,  V::Vsub,  V::Rsvd,  V::Vabs,  V::Vaddc, V::Vsubc, V::Rsvd,  V::Rsvd,
    V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Vsar,  V::Rsvd,  V::Rsvd,
    V::Vlt,   V::Veq,   V::Vne,   V::Vge,   V::Vcl,   V::Vch,   V::Vcr,   V::Vmrg,
    V::Vand,  V::Vnand, V::Vor,   V::Vnor,  V::Vxor,  V::Vnxor, V::Rsvd,  V::Rsvd,
    V::Vrcp,  V::Vrcpl, V::Vrcph, V::Vmov,  V::Vrsq,  V::Vrsql, V::Vrsqh, V::Vnop,
    V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Rsvd,  V::Vnull,
];

/// Decodes bits 5..0 of a vector computation.
#[must_use]
pub const fn decode_vector(word: u32) -> VectorOp {
    VECTOR[(word & 63) as usize]
}

/// Decodes bits 15..11 of a vector load or store.
#[must_use]
pub const fn decode_load_store(word: u32) -> Option<LoadStore> {
    match (word >> 11) & 31 {
        0 => Some(LoadStore::Byte),
        1 => Some(LoadStore::Short),
        2 => Some(LoadStore::Long),
        3 => Some(LoadStore::Double),
        4 => Some(LoadStore::Quad),
        5 => Some(LoadStore::Rest),
        6 => Some(LoadStore::Packed),
        7 => Some(LoadStore::UnsignedPacked),
        8 => Some(LoadStore::Half),
        9 => Some(LoadStore::Fourth),
        10 => Some(LoadStore::Wrap),
        11 => Some(LoadStore::Transpose),
        _ => None,
    }
}

const fn decode_special(word: u32) -> Op {
    match word & 63 {
        0 => Op::Sll,
        2 => Op::Srl,
        3 => Op::Sra,
        4 => Op::Sllv,
        6 => Op::Srlv,
        7 => Op::Srav,
        8 => Op::Jr,
        9 => Op::Jalr,
        13 => Op::Break,
        32 => Op::Add,
        33 => Op::Addu,
        34 => Op::Sub,
        35 => Op::Subu,
        36 => Op::And,
        37 => Op::Or,
        38 => Op::Xor,
        39 => Op::Nor,
        42 => Op::Slt,
        43 => Op::Sltu,
        _ => Op::Rsvd,
    }
}

const fn decode_regimm(word: u32) -> Op {
    match (word >> 16) & 31 {
        0 => Op::Bltz,
        1 => Op::Bgez,
        16 => Op::Bltzal,
        17 => Op::Bgezal,
        _ => Op::Rsvd,
    }
}

const fn decode_cop2(word: u32) -> Op {
    if word & (1 << 25) != 0 {
        return Op::Vector(decode_vector(word));
    }
    match (word >> 21) & 31 {
        0 => Op::Mfc2,
        2 => Op::Cfc2,
        4 => Op::Mtc2,
        6 => Op::Ctc2,
        _ => Op::Rsvd,
    }
}

/// Decodes one instruction word.
#[must_use]
pub const fn decode(word: u32) -> Op {
    match word >> 26 {
        0 => decode_special(word),
        1 => decode_regimm(word),
        2 => Op::J,
        3 => Op::Jal,
        4 => Op::Beq,
        5 => Op::Bne,
        6 => Op::Blez,
        7 => Op::Bgtz,
        8 => Op::Addi,
        9 => Op::Addiu,
        10 => Op::Slti,
        11 => Op::Sltiu,
        12 => Op::Andi,
        13 => Op::Ori,
        14 => Op::Xori,
        15 => Op::Lui,
        16 => match (word >> 21) & 31 {
            0 => Op::Mfc0,
            4 => Op::Mtc0,
            _ => Op::Rsvd,
        },
        18 => decode_cop2(word),
        32 => Op::Lb,
        33 => Op::Lh,
        35 => Op::Lw,
        36 => Op::Lbu,
        37 => Op::Lhu,
        39 => Op::Lwu,
        40 => Op::Sb,
        41 => Op::Sh,
        43 => Op::Sw,
        50 => match decode_load_store(word) {
            Some(form) => Op::Load(form),
            None => Op::Rsvd,
        },
        58 => match decode_load_store(word) {
            Some(form) => Op::Store(form),
            None => Op::Rsvd,
        },
        _ => Op::Rsvd,
    }
}

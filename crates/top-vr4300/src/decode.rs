// SPDX-License-Identifier: MPL-2.0
//! Instruction fields and the decode table (`official` \[1] figure 16-1 for
//! the integer unit and CP0, section 17.6 for coprocessor 1).
//!
//! Every instruction is one 32-bit word. Bits 31..26 select a row of the
//! primary map; rows 0 and 1 are sub-maps on bits 5..0 and 20..16; rows 16 and
//! 17 are the coprocessors, selected on bits 25..21 and then 5..0.
//!
//! The execution tables store the operation, unit, base clocks and access
//! rule together. Each entry is the ordinary decoder applied at compile
//! time to the selector of its row. Rows 16 and 17 still decode the full
//! word. Privilege, coprocessor enables and interlocks are always checked
//! at execution time, including on a decoded block hit.

use self::Op as O;

/// Decoded operation. The name follows the manual's mnemonic.
///
/// `Rsvd` is an encoding with no instruction. Under coprocessor 1 it raises
/// the unimplemented operation exception, except for the branches. `Cop2` covers every coprocessor 2 encoding,
/// moves and load/store forms alike; the part has no such unit and what
/// happens when `Status.CU2` is set is U-5104.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Op {
    Rsvd,
    // Shifts.
    Sll,
    Srl,
    Sra,
    Sllv,
    Srlv,
    Srav,
    Dsll,
    Dsrl,
    Dsra,
    Dsll32,
    Dsrl32,
    Dsra32,
    Dsllv,
    Dsrlv,
    Dsrav,
    // Jumps and branches.
    J,
    Jal,
    Jr,
    Jalr,
    Beq,
    Bne,
    Blez,
    Bgtz,
    Beql,
    Bnel,
    Blezl,
    Bgtzl,
    Bltz,
    Bgez,
    Bltzl,
    Bgezl,
    Bltzal,
    Bgezal,
    Bltzall,
    Bgezall,
    // Exceptions and traps.
    Syscall,
    Break,
    Sync,
    Tge,
    Tgeu,
    Tlt,
    Tltu,
    Teq,
    Tne,
    Tgei,
    Tgeiu,
    Tlti,
    Tltiu,
    Teqi,
    Tnei,
    // Multiply and divide.
    Mfhi,
    Mthi,
    Mflo,
    Mtlo,
    Mult,
    Multu,
    Div,
    Divu,
    Dmult,
    Dmultu,
    Ddiv,
    Ddivu,
    // Arithmetic and logic.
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
    Dadd,
    Daddu,
    Dsub,
    Dsubu,
    Addi,
    Addiu,
    Slti,
    Sltiu,
    Andi,
    Ori,
    Xori,
    Lui,
    Daddi,
    Daddiu,
    // Loads and stores.
    Lb,
    Lh,
    Lwl,
    Lw,
    Lbu,
    Lhu,
    Lwr,
    Lwu,
    Ldl,
    Ldr,
    Ld,
    Sb,
    Sh,
    Swl,
    Sw,
    Sdl,
    Sdr,
    Swr,
    Sd,
    Ll,
    Lld,
    Sc,
    Scd,
    Cache,
    // Coprocessor 0.
    Mfc0,
    Dmfc0,
    Mtc0,
    Dmtc0,
    Tlbr,
    Tlbwi,
    Tlbwr,
    Tlbp,
    Eret,
    /// A CP0 function code with no operation. The manual marks these codes as
    /// invalid but not raising the reserved-instruction exception.
    Cop0Invalid,
    // Coprocessor 1.
    Mfc1,
    Dmfc1,
    Cfc1,
    Mtc1,
    Dmtc1,
    Ctc1,
    Bc1f,
    Bc1t,
    Bc1fl,
    Bc1tl,
    Lwc1,
    Ldc1,
    Swc1,
    Sdc1,
    FAdd,
    FSub,
    FMul,
    FDiv,
    FSqrt,
    FAbs,
    FMov,
    FNeg,
    RoundL,
    TruncL,
    CeilL,
    FloorL,
    RoundW,
    TruncW,
    CeilW,
    FloorW,
    CvtS,
    CvtD,
    CvtW,
    CvtL,
    /// Compare; the condition is the low four bits of the word.
    FCmp,
    // Coprocessor 2.
    Cop2,
}

/// The part of the processor that executes an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Unit {
    Branch,
    Arithmetic,
    Logic,
    Shift,
    Multiply,
    Trap,
    Load,
    Store,
    /// Loads and stores of floating-point registers.
    FloatAccess,
    /// The floating-point unit under coprocessor 1, else system control and
    /// the instructions that only raise an exception.
    Other,
}

impl Unit {
    #[allow(clippy::too_many_lines)] // One row per operation.
    pub(crate) const fn of(op: Op) -> Self {
        match op {
            O::J
            | O::Jal
            | O::Jr
            | O::Jalr
            | O::Beq
            | O::Bne
            | O::Blez
            | O::Bgtz
            | O::Beql
            | O::Bnel
            | O::Blezl
            | O::Bgtzl
            | O::Bltz
            | O::Bgez
            | O::Bltzl
            | O::Bgezl
            | O::Bltzal
            | O::Bgezal
            | O::Bltzall
            | O::Bgezall
            | O::Bc1f
            | O::Bc1t
            | O::Bc1fl
            | O::Bc1tl => Self::Branch,
            O::Add
            | O::Addu
            | O::Sub
            | O::Subu
            | O::Addi
            | O::Addiu
            | O::Dadd
            | O::Daddu
            | O::Dsub
            | O::Dsubu
            | O::Daddi
            | O::Daddiu => Self::Arithmetic,
            O::And
            | O::Or
            | O::Xor
            | O::Nor
            | O::Andi
            | O::Ori
            | O::Xori
            | O::Lui
            | O::Slt
            | O::Sltu
            | O::Slti
            | O::Sltiu => Self::Logic,
            O::Sll
            | O::Srl
            | O::Sra
            | O::Sllv
            | O::Srlv
            | O::Srav
            | O::Dsll
            | O::Dsrl
            | O::Dsra
            | O::Dsll32
            | O::Dsrl32
            | O::Dsra32
            | O::Dsllv
            | O::Dsrlv
            | O::Dsrav => Self::Shift,
            O::Mfhi
            | O::Mthi
            | O::Mflo
            | O::Mtlo
            | O::Mult
            | O::Multu
            | O::Div
            | O::Divu
            | O::Dmult
            | O::Dmultu
            | O::Ddiv
            | O::Ddivu => Self::Multiply,
            O::Tge
            | O::Tgeu
            | O::Tlt
            | O::Tltu
            | O::Teq
            | O::Tne
            | O::Tgei
            | O::Tgeiu
            | O::Tlti
            | O::Tltiu
            | O::Teqi
            | O::Tnei => Self::Trap,
            O::Lb
            | O::Lbu
            | O::Lh
            | O::Lhu
            | O::Lw
            | O::Lwu
            | O::Ld
            | O::Ll
            | O::Lld
            | O::Lwl
            | O::Lwr
            | O::Ldl
            | O::Ldr => Self::Load,
            O::Sb | O::Sh | O::Sw | O::Sd | O::Sc | O::Scd | O::Swl | O::Swr | O::Sdl | O::Sdr => {
                Self::Store
            }
            O::Lwc1 | O::Ldc1 | O::Swc1 | O::Sdc1 => Self::FloatAccess,
            _ => Self::Other,
        }
    }
}

/// Operand format of a coprocessor 1 arithmetic instruction (bits 25..21).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Format {
    Single = 16,
    Double = 17,
    Word = 20,
    Long = 21,
}

/// Bits 31..26.
#[must_use]
pub const fn opcode(word: u32) -> u32 {
    word >> 26
}

/// Bits 25..21: source register, or the coprocessor sub-operation.
#[must_use]
pub const fn rs(word: u32) -> u32 {
    (word >> 21) & 31
}

/// Bits 20..16: second source or destination register.
#[must_use]
pub const fn rt(word: u32) -> u32 {
    (word >> 16) & 31
}

/// Bits 15..11: destination register.
#[must_use]
pub const fn rd(word: u32) -> u32 {
    (word >> 11) & 31
}

/// Bits 10..6: shift amount.
#[must_use]
pub const fn sa(word: u32) -> u32 {
    (word >> 6) & 31
}

/// Bits 5..0.
#[must_use]
pub const fn funct(word: u32) -> u32 {
    word & 63
}

/// Bits 15..0, zero-extended by the logical immediates.
#[must_use]
pub const fn immediate(word: u32) -> u16 {
    word as u16
}

/// Bits 15..0, sign-extended by arithmetic immediates, offsets and branches.
#[must_use]
pub fn signed_immediate(word: u32) -> i64 {
    i64::from(word as u16 as i16)
}

/// Bits 25..0: the word index of `J` and `JAL`.
#[must_use]
pub const fn target(word: u32) -> u32 {
    word & 0x03ff_ffff
}

/// The operand format of a coprocessor 1 word, when bits 25..21 name one.
#[must_use]
pub const fn format(word: u32) -> Option<Format> {
    match rs(word) {
        16 => Some(Format::Single),
        17 => Some(Format::Double),
        20 => Some(Format::Word),
        21 => Some(Format::Long),
        _ => None,
    }
}

/// Primary map, bits 31..26. Rows 0, 1, 16 and 17 are sub-maps handled by
/// [`decode`] and hold `Rsvd` here.
#[rustfmt::skip]
const PRIMARY: [Op; 64] = [
    O::Rsvd, O::Rsvd, O::J,    O::Jal,   O::Beq,  O::Bne,  O::Blez,  O::Bgtz,
    O::Addi, O::Addiu, O::Slti, O::Sltiu, O::Andi, O::Ori, O::Xori,  O::Lui,
    O::Rsvd, O::Rsvd, O::Cop2, O::Rsvd,  O::Beql, O::Bnel, O::Blezl, O::Bgtzl,
    O::Daddi, O::Daddiu, O::Ldl, O::Ldr, O::Rsvd, O::Rsvd, O::Rsvd,  O::Rsvd,
    O::Lb,   O::Lh,   O::Lwl,  O::Lw,    O::Lbu,  O::Lhu,  O::Lwr,   O::Lwu,
    O::Sb,   O::Sh,   O::Swl,  O::Sw,    O::Sdl,  O::Sdr,  O::Swr,   O::Cache,
    O::Ll,   O::Lwc1, O::Cop2, O::Rsvd,  O::Lld,  O::Ldc1, O::Cop2,  O::Ld,
    O::Sc,   O::Swc1, O::Cop2, O::Rsvd,  O::Scd,  O::Sdc1, O::Cop2,  O::Sd,
];

/// `SPECIAL` map, bits 5..0 of a word whose primary row is 0.
#[rustfmt::skip]
const SPECIAL: [Op; 64] = [
    O::Sll,  O::Rsvd,  O::Srl,  O::Sra,  O::Sllv,    O::Rsvd,   O::Srlv,   O::Srav,
    O::Jr,   O::Jalr,  O::Rsvd, O::Rsvd, O::Syscall, O::Break,  O::Rsvd,   O::Sync,
    O::Mfhi, O::Mthi,  O::Mflo, O::Mtlo, O::Dsllv,   O::Rsvd,   O::Dsrlv,  O::Dsrav,
    O::Mult, O::Multu, O::Div,  O::Divu, O::Dmult,   O::Dmultu, O::Ddiv,   O::Ddivu,
    O::Add,  O::Addu,  O::Sub,  O::Subu, O::And,     O::Or,     O::Xor,    O::Nor,
    O::Rsvd, O::Rsvd,  O::Slt,  O::Sltu, O::Dadd,    O::Daddu,  O::Dsub,   O::Dsubu,
    O::Tge,  O::Tgeu,  O::Tlt,  O::Tltu, O::Teq,     O::Rsvd,   O::Tne,    O::Rsvd,
    O::Dsll, O::Rsvd,  O::Dsrl, O::Dsra, O::Dsll32,  O::Rsvd,   O::Dsrl32, O::Dsra32,
];

/// `REGIMM` map, bits 20..16 of a word whose primary row is 1.
#[rustfmt::skip]
const REGIMM: [Op; 32] = [
    O::Bltz,   O::Bgez,   O::Bltzl,   O::Bgezl,   O::Rsvd, O::Rsvd, O::Rsvd, O::Rsvd,
    O::Tgei,   O::Tgeiu,  O::Tlti,    O::Tltiu,   O::Teqi, O::Rsvd, O::Tnei, O::Rsvd,
    O::Bltzal, O::Bgezal, O::Bltzall, O::Bgezall, O::Rsvd, O::Rsvd, O::Rsvd, O::Rsvd,
    O::Rsvd,   O::Rsvd,   O::Rsvd,    O::Rsvd,    O::Rsvd, O::Rsvd, O::Rsvd, O::Rsvd,
];

/// Coprocessor 1 map for the single and double formats, bits 5..0.
#[rustfmt::skip]
const FLOAT: [Op; 64] = [
    O::FAdd,   O::FSub,   O::FMul,  O::FDiv,   O::FSqrt,  O::FAbs,   O::FMov,  O::FNeg,
    O::RoundL, O::TruncL, O::CeilL, O::FloorL, O::RoundW, O::TruncW, O::CeilW, O::FloorW,
    O::Rsvd,   O::Rsvd,   O::Rsvd,  O::Rsvd,   O::Rsvd,   O::Rsvd,   O::Rsvd,  O::Rsvd,
    O::Rsvd,   O::Rsvd,   O::Rsvd,  O::Rsvd,   O::Rsvd,   O::Rsvd,   O::Rsvd,  O::Rsvd,
    O::CvtS,   O::CvtD,   O::Rsvd,  O::Rsvd,   O::CvtW,   O::CvtL,   O::Rsvd,  O::Rsvd,
    O::Rsvd,   O::Rsvd,   O::Rsvd,  O::Rsvd,   O::Rsvd,   O::Rsvd,   O::Rsvd,  O::Rsvd,
    O::FCmp,   O::FCmp,   O::FCmp,  O::FCmp,   O::FCmp,   O::FCmp,   O::FCmp,  O::FCmp,
    O::FCmp,   O::FCmp,   O::FCmp,  O::FCmp,   O::FCmp,   O::FCmp,   O::FCmp,  O::FCmp,
];

const fn decode_cop0(word: u32) -> Op {
    match rs(word) {
        0 => Op::Mfc0,
        1 => Op::Dmfc0,
        4 => Op::Mtc0,
        5 => Op::Dmtc0,
        16..=31 => match funct(word) {
            1 => Op::Tlbr,
            2 => Op::Tlbwi,
            6 => Op::Tlbwr,
            8 => Op::Tlbp,
            24 => Op::Eret,
            16 => Op::Rsvd,
            _ => Op::Cop0Invalid,
        },
        _ => Op::Rsvd,
    }
}

const fn decode_cop1(word: u32) -> Op {
    match rs(word) {
        0 => Op::Mfc1,
        1 => Op::Dmfc1,
        2 => Op::Cfc1,
        4 => Op::Mtc1,
        5 => Op::Dmtc1,
        6 => Op::Ctc1,
        // Values above 3 raise the reserved-instruction exception.
        8 => match rt(word) {
            0 => Op::Bc1f,
            1 => Op::Bc1t,
            2 => Op::Bc1fl,
            3 => Op::Bc1tl,
            _ => Op::Rsvd,
        },
        16 | 17 => FLOAT[funct(word) as usize],
        // The fixed-point formats only convert to floating point.
        20 | 21 => match funct(word) {
            32 => Op::CvtS,
            33 => Op::CvtD,
            _ => Op::Rsvd,
        },
        _ => Op::Rsvd,
    }
}

/// Decodes one instruction word.
#[inline]
#[must_use]
pub const fn decode(word: u32) -> Op {
    match opcode(word) {
        0 => SPECIAL[funct(word) as usize],
        1 => REGIMM[rt(word) as usize],
        16 => decode_cop0(word),
        17 => decode_cop1(word),
        row => PRIMARY[row as usize],
    }
}

/// The integer instructions that need 64-bit addressing outside kernel mode.
const fn is_double(op: Op) -> bool {
    matches!(
        op,
        Op::Dadd
            | Op::Daddi
            | Op::Daddiu
            | Op::Daddu
            | Op::Ddiv
            | Op::Ddivu
            | Op::Dmult
            | Op::Dmultu
            | Op::Dsll
            | Op::Dsll32
            | Op::Dsllv
            | Op::Dsra
            | Op::Dsra32
            | Op::Dsrav
            | Op::Dsrl
            | Op::Dsrl32
            | Op::Dsrlv
            | Op::Dsub
            | Op::Dsubu
            | Op::Ld
            | Op::Ldl
            | Op::Ldr
            | Op::Lld
            | Op::Scd
            | Op::Sd
            | Op::Sdl
            | Op::Sdr
    )
}

/// Which check the instruction needs against the current CP0 Status.
/// The primary opcode selects the coprocessor even for reserved encodings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccessRule {
    Any,
    Double,
    Cop0,
    Cop1,
    Cop2,
}

/// The parts of execution that depend only on the instruction selector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Operation {
    pub op: Op,
    pub unit: Unit,
    pub clocks: u8,
    pub access: AccessRule,
}

impl Operation {
    const fn decode(word: u32) -> Self {
        let op = decode(word);
        let access = match opcode(word) {
            16 | 47 => AccessRule::Cop0,
            17 | 49 | 53 | 57 | 61 => AccessRule::Cop1,
            18 | 50 | 54 | 58 | 62 => AccessRule::Cop2,
            _ if is_double(op) => AccessRule::Double,
            _ => AccessRule::Any,
        };
        let clocks = word_clocks(op, word);
        assert!(clocks <= u8::MAX as u32);
        Self {
            op,
            unit: Unit::of(op),
            clocks: clocks as u8,
            access,
        }
    }

    const fn table<const N: usize>(base: u32, shift: u32) -> [Self; N] {
        let mut table = [Self::decode(0); N];
        let mut index = 0;
        while index < N {
            table[index] = Self::decode(base | (index as u32) << shift);
            index += 1;
        }
        table
    }

    #[inline]
    pub(crate) const fn lookup(word: u32) -> Self {
        const ROWS: [Operation; PRIMARY.len()] = Operation::table(0, 26);
        const FUNCTIONS: [Operation; SPECIAL.len()] = Operation::table(0, 0);
        const IMMEDIATES: [Operation; REGIMM.len()] = Operation::table(1 << 26, 16);
        match opcode(word) {
            0 => FUNCTIONS[funct(word) as usize],
            1 => IMMEDIATES[rt(word) as usize],
            16 | 17 => Self::decode(word),
            row => ROWS[row as usize],
        }
    }
}

/// Pipeline clocks an integer instruction occupies (quirk 5 of the crate
/// header). Instructions without a multi-clock entry in the manual's table
/// return 1. The load interlock, cache misses, bus waits and the
/// floating-point unit ([`float_clocks`]) are not included.
#[must_use]
pub const fn clocks(op: Op) -> u32 {
    match op {
        Op::Mult | Op::Multu => 5,
        Op::Dmult | Op::Dmultu => 8,
        Op::Div | Op::Divu => 37,
        Op::Ddiv | Op::Ddivu => 69,
        _ => 1,
    }
}

/// Pipeline clocks of a floating-point instruction (`official` \[1] table
/// 7-14). A following instruction that uses the result waits one more.
/// `None` means the table has no entry: the operation is not defined for
/// that operand format, or `op` is not a floating-point operation.
#[must_use]
pub const fn float_clocks(op: Op, format: Format) -> Option<u32> {
    match (op, format) {
        (Op::FAdd | Op::FSub, Format::Single | Format::Double) => Some(3),
        (Op::FMul, Format::Double) => Some(8),
        (Op::FDiv | Op::FSqrt, Format::Single) => Some(29),
        (Op::FDiv | Op::FSqrt, Format::Double) => Some(58),
        (Op::FAbs | Op::FMov | Op::FNeg | Op::FCmp, Format::Single | Format::Double)
        | (Op::CvtD, Format::Single) => Some(1),
        (Op::CvtS, Format::Double) => Some(2),
        (Op::FMul, Format::Single)
        | (
            Op::RoundL
            | Op::TruncL
            | Op::CeilL
            | Op::FloorL
            | Op::RoundW
            | Op::TruncW
            | Op::CeilW
            | Op::FloorW
            | Op::CvtW
            | Op::CvtL,
            Format::Single | Format::Double,
        )
        | (Op::CvtS | Op::CvtD, Format::Word | Format::Long) => Some(5),
        _ => None,
    }
}

/// Pipeline clocks of any instruction, without interlocks, cache misses or
/// bus waits: [`float_clocks`] for a floating-point operation, else
/// [`clocks`].
#[must_use]
pub const fn word_clocks(op: Op, word: u32) -> u32 {
    if opcode(word) == 17
        && let Some(format) = format(word)
        && let Some(spent) = float_clocks(op, format)
    {
        return spent;
    }
    clocks(op)
}

/// Exercise every combination of fields read by decode, including reserved
/// encodings. Also vary the ten operand bits omitted from the table keys.
#[test]
fn execution_tables_match_the_word_decoder() {
    for selector in 0..1_u32 << 22 {
        let word = (selector >> 6) << 16 | (!selector & 0x3ff) << 6 | (selector & 63);
        let op = decode(word);
        let info = Operation::lookup(word);
        assert_eq!(info.op, op, "{word:08x}");
        assert_eq!(info.unit, Unit::of(op), "{word:08x}");
        assert_eq!(u32::from(info.clocks), word_clocks(op, word), "{word:08x}");
        assert_eq!(info.access, Operation::decode(word).access, "{word:08x}");
    }
}

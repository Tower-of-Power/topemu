// SPDX-License-Identifier: MPL-2.0
//! Decode rows of the instructions added after `ARMv4T`.
//!
//! One row is `(mask, value)` over the 32-bit ARM instruction word (or the 16-bit Thumb
//! word), the mnemonic group, and the first architecture level that has it. A word matches a
//! row when `word & mask == value`. No two rows match the same word, so their order says
//! nothing (tested).
//!
//! `table_of` builds the second decode table of a level from the rows. That table is indexed
//! by bits 27:20 and 7:4, so a place in it means only that a row can match; the executors
//! test the other fixed bits. Its tests prove that every place gets at most one class, and
//! that an addition only takes places which `ARMv4T` leaves undefined.
//!
//! The condition field (bits 31:28) is outside every mask except for the unconditional
//! instructions, whose rows include `1111`.
//!
//! # What was checked, and how
//!
//! The rows were first written from memory. Since then:
//!
//! 1. Encoding diagrams: the fixed bits of every row were compared with the diagram on the
//!    instruction's page. ARM DDI 0100I chapter A4 for the ARM rows (including the 36 pages
//!    of the parallel group), chapter A7 for the Thumb rows, and ARM DDI 0406C chapter A8 for
//!    the seven `ARMv6K` rows, which the first manual does not have. No row is unread.
//! 2. Assembler: the unit tests hold at least one word per row as assembled by `llvm-mc`.
//! 3. Disassembler: `tools/arm_v6_decode_compare.py` compares the ARM rows with LLVM's
//!    disassembler on 75 200 words, of which LLVM decodes about 47 000. It needs `llvm-mc`
//!    on the machine, so it is a procedure to repeat after a change and not a test. The
//!    Thumb rows are not part of it.
//!
//! Not checked: anything on a real core (U-5403).
//!
//! Three kinds of row differ from their page on purpose. A name with a slash covers two
//! instructions that differ only in a register field of 15. `CPY` covers two low registers
//! only: with a high register the word was already `MOV` in `ARMv4T`. `LDRD`, `STRD`, `PLD`,
//! `LDC2` and `STC2` also test bits that the text or the addressing mode fixes.
//!
//! Reserved fields: the manual calls an instruction with the right decode bits (27:20 and
//! 7:4) and a wrong should-be-zero or should-be-one field UNPREDICTABLE, not UNDEFINED
//! (section A3.16, rule 2). Some rows here test those fields and some do not; both are
//! allowed, and what the core of this machine does is not known (U-5401).

use crate::level::Arch;

/// What the core does with an added instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Added {
    /// No addition: the place is undefined at this level too.
    Nothing,
    /// CDP2, MCR2, MRC2 (unconditional).
    Coprocessor,
    /// BLX with a register.
    LinkExchange,
    /// BLX with an offset (unconditional).
    LinkExchangeImm,
    /// BXJ.
    Jazelle,
    Clz,
    /// BKPT.
    Breakpoint,
    /// PLD (unconditional).
    Preload,
    /// QADD, QSUB, QDADD, QDSUB.
    Saturating,
    /// `SMLAxy`, `SMLAWy`, `SMULWy`, `SMLALxy`, `SMULxy`.
    MulHalf,
    /// LDRD, STRD.
    Double,
    /// MCRR, MRRC.
    CoprocessorPair,
    /// LDC2, STC2 (unconditional).
    CoprocessorMemory,
    /// SETEND (unconditional).
    Endian,
    /// CPS (unconditional).
    ProcessorState,
    /// SRS, RFE (unconditional).
    ReturnState,
    /// LDREX, STREX and their other sizes, CLREX.
    Exclusive,
    Umaal,
    /// REV, REV16, REVSH.
    Reverse,
    /// SSAT16, USAT16.
    SaturateHalves,
    /// SEL.
    Select,
    /// SXTB to UXTAH.
    Extend,
    /// PKHBT, PKHTB.
    Pack,
    /// SSAT, USAT.
    Saturate,
    /// The parallel additions and subtractions.
    Parallel,
    /// SMLAD to SMLSLD.
    MulDual,
    /// SMMLA, SMMUL, SMMLS.
    MulHigh,
    /// USAD8, USADA8.
    Differences,
}

/// The table of a level without additions.
pub(crate) static NOTHING: [Added; 4096] = [Added::Nothing; 4096];
/// `ARMv6`.
pub(crate) static V6_TABLE: [Added; 4096] = table_of(Arch::V6);

/// One decode row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    pub mask: u32,
    pub value: u32,
    pub name: &'static str,
    pub level: Arch,
    /// What the core does with it. The Thumb decoder does not use this field.
    pub(crate) added: Added,
}

const fn row(mask: u32, value: u32, name: &'static str, level: Arch, added: Added) -> Row {
    Row {
        mask,
        value,
        name,
        level,
        added,
    }
}

const fn thumb_row(mask: u32, value: u32, name: &'static str, level: Arch) -> Row {
    row(mask, value, name, level, Added::Nothing)
}

/// Value of the row that stands for the whole parallel add and subtract group.
const PARALLEL_VALUE: u32 = 0x0600_0010;

/// ARM-state additions.
pub const ARM_ROWS: &[Row] = &[
    // Unconditional space (cond = 1111).
    row(
        0xFE00_0000,
        0xFA00_0000,
        "BLX imm",
        Arch::V5T,
        Added::LinkExchangeImm,
    ),
    row(
        0xFF70_F000,
        0xF550_F000,
        "PLD immediate",
        Arch::V5TE,
        Added::Preload,
    ),
    row(
        0xFF70_F010,
        0xF750_F000,
        "PLD register",
        Arch::V5TE,
        Added::Preload,
    ),
    row(0xFFFF_FDFF, 0xF101_0000, "SETEND", Arch::V6, Added::Endian),
    row(
        0xFFF1_FE20,
        0xF100_0000,
        "CPS",
        Arch::V6,
        Added::ProcessorState,
    ),
    row(
        0xFE5F_FFE0,
        0xF84D_0500,
        "SRS",
        Arch::V6,
        Added::ReturnState,
    ),
    row(
        0xFE50_FFFF,
        0xF810_0A00,
        "RFE",
        Arch::V6,
        Added::ReturnState,
    ),
    row(
        0xFFFF_FFFF,
        0xF57F_F01F,
        "CLREX",
        Arch::V6K,
        Added::Exclusive,
    ),
    // Coprocessor forms (figure A3-6). `P` = `U` = `W` = 0 is not a load or store: bit 22
    // then selects the double register transfers, and clear it is undefined.
    row(
        0xFF00_0010,
        0xFE00_0000,
        "CDP2",
        Arch::V5T,
        Added::Coprocessor,
    ),
    row(
        0xFF10_0010,
        0xFE00_0010,
        "MCR2",
        Arch::V5T,
        Added::Coprocessor,
    ),
    row(
        0xFF10_0010,
        0xFE10_0010,
        "MRC2",
        Arch::V5T,
        Added::Coprocessor,
    ),
    row(
        0xFF10_0000,
        0xFD10_0000,
        "LDC2 offset or pre-indexed",
        Arch::V5T,
        Added::CoprocessorMemory,
    ),
    row(
        0xFF90_0000,
        0xFC90_0000,
        "LDC2 upward",
        Arch::V5T,
        Added::CoprocessorMemory,
    ),
    row(
        0xFFB0_0000,
        0xFC30_0000,
        "LDC2 downward",
        Arch::V5T,
        Added::CoprocessorMemory,
    ),
    row(
        0xFF10_0000,
        0xFD00_0000,
        "STC2 offset or pre-indexed",
        Arch::V5T,
        Added::CoprocessorMemory,
    ),
    row(
        0xFF90_0000,
        0xFC80_0000,
        "STC2 upward",
        Arch::V5T,
        Added::CoprocessorMemory,
    ),
    row(
        0xFFB0_0000,
        0xFC20_0000,
        "STC2 downward",
        Arch::V5T,
        Added::CoprocessorMemory,
    ),
    row(
        0xFFF0_0000,
        0xFC40_0000,
        "MCRR2",
        Arch::V6,
        Added::CoprocessorPair,
    ),
    row(
        0xFFF0_0000,
        0xFC50_0000,
        "MRRC2",
        Arch::V6,
        Added::CoprocessorPair,
    ),
    // Miscellaneous instructions in the data-processing space.
    row(
        0x0FFF_FFF0,
        0x012F_FF30,
        "BLX reg",
        Arch::V5T,
        Added::LinkExchange,
    ),
    row(0x0FFF_FFF0, 0x012F_FF20, "BXJ", Arch::V5TEJ, Added::Jazelle),
    row(0x0FFF_0FF0, 0x016F_0F10, "CLZ", Arch::V5T, Added::Clz),
    row(
        0xFFF0_00F0,
        0xE120_0070,
        "BKPT",
        Arch::V5T,
        Added::Breakpoint,
    ),
    row(
        0x0FF0_0FF0,
        0x0100_0050,
        "QADD",
        Arch::V5TE,
        Added::Saturating,
    ),
    row(
        0x0FF0_0FF0,
        0x0120_0050,
        "QSUB",
        Arch::V5TE,
        Added::Saturating,
    ),
    row(
        0x0FF0_0FF0,
        0x0140_0050,
        "QDADD",
        Arch::V5TE,
        Added::Saturating,
    ),
    row(
        0x0FF0_0FF0,
        0x0160_0050,
        "QDSUB",
        Arch::V5TE,
        Added::Saturating,
    ),
    row(
        0x0FF0_0090,
        0x0100_0080,
        "SMLAxy",
        Arch::V5TE,
        Added::MulHalf,
    ),
    row(
        0x0FF0_00B0,
        0x0120_0080,
        "SMLAWy",
        Arch::V5TE,
        Added::MulHalf,
    ),
    row(
        0x0FF0_00B0,
        0x0120_00A0,
        "SMULWy",
        Arch::V5TE,
        Added::MulHalf,
    ),
    row(
        0x0FF0_0090,
        0x0140_0080,
        "SMLALxy",
        Arch::V5TE,
        Added::MulHalf,
    ),
    row(
        0x0FF0_0090,
        0x0160_0080,
        "SMULxy",
        Arch::V5TE,
        Added::MulHalf,
    ),
    // An odd `Rd` is UNDEFINED for these two (A4.1.26, A4.1.102).
    row(0x0E10_10F0, 0x0000_00D0, "LDRD", Arch::V5TE, Added::Double),
    row(0x0E10_10F0, 0x0000_00F0, "STRD", Arch::V5TE, Added::Double),
    row(
        0x0FF0_0000,
        0x0C40_0000,
        "MCRR",
        Arch::V5TE,
        Added::CoprocessorPair,
    ),
    row(
        0x0FF0_0000,
        0x0C50_0000,
        "MRRC",
        Arch::V5TE,
        Added::CoprocessorPair,
    ),
    row(0x0FF0_00F0, 0x0040_0090, "UMAAL", Arch::V6, Added::Umaal),
    row(
        0x0FF0_0FFF,
        0x0190_0F9F,
        "LDREX",
        Arch::V6,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FF0,
        0x0180_0F90,
        "STREX",
        Arch::V6,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FFF,
        0x01B0_0F9F,
        "LDREXD",
        Arch::V6K,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FF0,
        0x01A0_0F90,
        "STREXD",
        Arch::V6K,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FFF,
        0x01D0_0F9F,
        "LDREXB",
        Arch::V6K,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FF0,
        0x01C0_0F90,
        "STREXB",
        Arch::V6K,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FFF,
        0x01F0_0F9F,
        "LDREXH",
        Arch::V6K,
        Added::Exclusive,
    ),
    row(
        0x0FF0_0FF0,
        0x01E0_0F90,
        "STREXH",
        Arch::V6K,
        Added::Exclusive,
    ),
    // Media space (bits 27:25 = 011, bit 4 = 1). Specific rows first.
    row(0x0FFF_0FF0, 0x06BF_0F30, "REV", Arch::V6, Added::Reverse),
    row(0x0FFF_0FF0, 0x06BF_0FB0, "REV16", Arch::V6, Added::Reverse),
    row(0x0FFF_0FF0, 0x06FF_0FB0, "REVSH", Arch::V6, Added::Reverse),
    row(
        0x0FF0_0FF0,
        0x06A0_0F30,
        "SSAT16",
        Arch::V6,
        Added::SaturateHalves,
    ),
    row(
        0x0FF0_0FF0,
        0x06E0_0F30,
        "USAT16",
        Arch::V6,
        Added::SaturateHalves,
    ),
    row(0x0FF0_0FF0, 0x0680_0FB0, "SEL", Arch::V6, Added::Select),
    row(
        0x0FF0_03F0,
        0x0680_0070,
        "SXTAB16/SXTB16",
        Arch::V6,
        Added::Extend,
    ),
    row(
        0x0FF0_03F0,
        0x06A0_0070,
        "SXTAB/SXTB",
        Arch::V6,
        Added::Extend,
    ),
    row(
        0x0FF0_03F0,
        0x06B0_0070,
        "SXTAH/SXTH",
        Arch::V6,
        Added::Extend,
    ),
    row(
        0x0FF0_03F0,
        0x06C0_0070,
        "UXTAB16/UXTB16",
        Arch::V6,
        Added::Extend,
    ),
    row(
        0x0FF0_03F0,
        0x06E0_0070,
        "UXTAB/UXTB",
        Arch::V6,
        Added::Extend,
    ),
    row(
        0x0FF0_03F0,
        0x06F0_0070,
        "UXTAH/UXTH",
        Arch::V6,
        Added::Extend,
    ),
    row(0x0FF0_0070, 0x0680_0010, "PKHBT", Arch::V6, Added::Pack),
    row(0x0FF0_0070, 0x0680_0050, "PKHTB", Arch::V6, Added::Pack),
    row(0x0FE0_0030, 0x06A0_0010, "SSAT", Arch::V6, Added::Saturate),
    row(0x0FE0_0030, 0x06E0_0010, "USAT", Arch::V6, Added::Saturate),
    // Parallel add and subtract: prefix in bits 22:20, operation in bits 7:5. The prefix
    // values 000 and 100 and the operations 101 and 110 are rejected by
    // `simd::Prefix::from_bits` and `simd::Op::from_bits`.
    row(
        0x0F80_0010,
        PARALLEL_VALUE,
        "parallel add/sub",
        Arch::V6,
        Added::Parallel,
    ),
    row(
        0x0FF0_00D0,
        0x0700_0010,
        "SMLAD/SMUAD",
        Arch::V6,
        Added::MulDual,
    ),
    row(
        0x0FF0_00D0,
        0x0700_0050,
        "SMLSD/SMUSD",
        Arch::V6,
        Added::MulDual,
    ),
    row(0x0FF0_00D0, 0x0740_0010, "SMLALD", Arch::V6, Added::MulDual),
    row(0x0FF0_00D0, 0x0740_0050, "SMLSLD", Arch::V6, Added::MulDual),
    row(
        0x0FF0_00D0,
        0x0750_0010,
        "SMMLA/SMMUL",
        Arch::V6,
        Added::MulHigh,
    ),
    row(0x0FF0_00D0, 0x0750_00D0, "SMMLS", Arch::V6, Added::MulHigh),
    row(
        0x0FF0_00F0,
        0x0780_0010,
        "USADA8/USAD8",
        Arch::V6,
        Added::Differences,
    ),
];

/// Thumb-state additions (16-bit words in the low half).
pub const THUMB_ROWS: &[Row] = &[
    thumb_row(0xFF87, 0x4780, "BLX reg", Arch::V5T),
    thumb_row(0xF801, 0xE800, "BLX suffix", Arch::V5T),
    thumb_row(0xFF00, 0xBE00, "BKPT", Arch::V5T),
    thumb_row(0xFFC0, 0x4600, "CPY", Arch::V6),
    thumb_row(0xFFC0, 0xB200, "SXTH", Arch::V6),
    thumb_row(0xFFC0, 0xB240, "SXTB", Arch::V6),
    thumb_row(0xFFC0, 0xB280, "UXTH", Arch::V6),
    thumb_row(0xFFC0, 0xB2C0, "UXTB", Arch::V6),
    thumb_row(0xFFC0, 0xBA00, "REV", Arch::V6),
    thumb_row(0xFFC0, 0xBA40, "REV16", Arch::V6),
    thumb_row(0xFFC0, 0xBAC0, "REVSH", Arch::V6),
    thumb_row(0xFFF7, 0xB650, "SETEND", Arch::V6),
    thumb_row(0xFFE8, 0xB660, "CPS", Arch::V6),
];

fn first(rows: &'static [Row], word: u32, level: Arch) -> Option<&'static Row> {
    rows.iter()
        .find(|r| r.level <= level && word & r.mask == r.value)
}

/// Reject PC operands and a store status register aliased to an input (A4, LDREX/STREX).
pub(super) const fn valid_word_exclusive(word: u32) -> bool {
    let base = (word >> 16) & 15;
    let dest = (word >> 12) & 15;
    let source = word & 15;
    base != 15
        && dest != 15
        && (word & (1 << 20) != 0 || (source != 15 && dest != base && dest != source))
}

/// The added ARM-state instruction `word` encodes at `level`, if any. A word whose condition
/// field is `1111` can only match a row of the unconditional space; the parallel group is
/// matched only for its 36 allocated prefix and operation pairs.
#[must_use]
pub fn lookup_arm(word: u32, level: Arch) -> Option<&'static Row> {
    let row = first(ARM_ROWS, word, level)?;
    let unconditional_row = row.mask >> 28 == 0xF && row.value >> 28 == 0xF;
    if (word >> 28 == 0xF) != unconditional_row {
        return None;
    }
    if row.added == Added::Exclusive && row.level == Arch::V6 && !valid_word_exclusive(word) {
        return None;
    }
    if row.value == PARALLEL_VALUE
        && (super::simd::Prefix::from_bits(word >> 20).is_none()
            || super::simd::Op::from_bits(word >> 5).is_none())
    {
        return None;
    }
    Some(row)
}

/// The added Thumb-state instruction `half` encodes at `level`, if any.
#[must_use]
pub fn lookup_thumb(half: u16, level: Arch) -> Option<&'static Row> {
    first(THUMB_ROWS, u32::from(half), level)
}

/// The index of the decode table that `word` has: bits 27:20 and 7:4.
pub(crate) const fn place(word: u32) -> u32 {
    ((word >> 16) & 0xFF0) | ((word >> 4) & 0xF)
}

/// Whether a table place belongs to a gap of the parallel group: prefix 000 or 100, or
/// operation 101 or 110.
const fn parallel_gap(place: u32) -> bool {
    super::simd::Prefix::from_bits(place >> 4).is_none()
        || super::simd::Op::from_bits(place >> 1).is_none()
}

/// The additions up to `level`, by [`place`]. The unconditional rows are not part of it: they
/// have the same bits 27:20 as other instructions.
const fn table_of(level: Arch) -> [Added; 4096] {
    let mut table = [Added::Nothing; 4096];
    let mut i = 0;
    while i < ARM_ROWS.len() {
        let row = ARM_ROWS[i];
        i += 1;
        if row.mask >> 28 != 0 && row.value >> 28 == 0xF || row.level as u8 > level as u8 {
            continue;
        }
        // Walk the places whose fixed bits are those of the row, by counting through the
        // free ones.
        let fixed = place(row.value);
        let free = !place(row.mask) & 0xFFF;
        let mut bits = 0;
        loop {
            let at = fixed | bits;
            if row.value != PARALLEL_VALUE || !parallel_gap(at) {
                table[at as usize] = row.added;
            }
            bits = bits.wrapping_sub(free) & free;
            if bits == 0 {
                break;
            }
        }
    }
    table
}

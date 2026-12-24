// SPDX-License-Identifier: MPL-2.0
//! Decode rows of the instructions added after `ARMv4T`.
//!
//! One row is `(mask, value)` over the 32-bit ARM instruction word (or the 16-bit Thumb
//! word), the mnemonic group, and the first architecture level that has it. A word matches a
//! row when `word & mask == value`. Rows are ordered so that a more specific row comes
//! before a more general one that it overlaps; the generator of the real decode table
//! (ticket A-01) must keep that order or prove the rows disjoint.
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

/// Architecture level at which an instruction first exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Level {
    /// `ARMv5T`.
    V5T = 0,
    /// `ARMv5TE`.
    V5TE = 1,
    /// `ARMv5TEJ`.
    V5TEJ = 2,
    /// `ARMv6`.
    V6 = 3,
    /// `ARMv6K` (ARM1136 r1 and later; U-5401).
    V6K = 4,
}

/// One decode row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    pub mask: u32,
    pub value: u32,
    pub name: &'static str,
    pub level: Level,
}

const fn row(mask: u32, value: u32, name: &'static str, level: Level) -> Row {
    Row {
        mask,
        value,
        name,
        level,
    }
}

/// Value of the row that stands for the whole parallel add and subtract group.
const PARALLEL_VALUE: u32 = 0x0600_0010;

/// ARM-state additions.
pub const ARM_ROWS: &[Row] = &[
    // Unconditional space (cond = 1111).
    row(0xFE00_0000, 0xFA00_0000, "BLX imm", Level::V5T),
    row(0xFF70_F000, 0xF550_F000, "PLD immediate", Level::V5TE),
    row(0xFF70_F010, 0xF750_F000, "PLD register", Level::V5TE),
    row(0xFFFF_FDFF, 0xF101_0000, "SETEND", Level::V6),
    row(0xFFF1_FE20, 0xF100_0000, "CPS", Level::V6),
    row(0xFE5F_FFE0, 0xF84D_0500, "SRS", Level::V6),
    row(0xFE50_FFFF, 0xF810_0A00, "RFE", Level::V6),
    row(0xFFFF_FFFF, 0xF57F_F01F, "CLREX", Level::V6K),
    // Coprocessor forms (figure A3-6). `P` = `U` = `W` = 0 is not a load or store: bit 22
    // then selects the double register transfers, and clear it is undefined.
    row(0xFF00_0010, 0xFE00_0000, "CDP2", Level::V5T),
    row(0xFF10_0010, 0xFE00_0010, "MCR2", Level::V5T),
    row(0xFF10_0010, 0xFE10_0010, "MRC2", Level::V5T),
    row(
        0xFF10_0000,
        0xFD10_0000,
        "LDC2 offset or pre-indexed",
        Level::V5T,
    ),
    row(0xFF90_0000, 0xFC90_0000, "LDC2 upward", Level::V5T),
    row(0xFFB0_0000, 0xFC30_0000, "LDC2 downward", Level::V5T),
    row(
        0xFF10_0000,
        0xFD00_0000,
        "STC2 offset or pre-indexed",
        Level::V5T,
    ),
    row(0xFF90_0000, 0xFC80_0000, "STC2 upward", Level::V5T),
    row(0xFFB0_0000, 0xFC20_0000, "STC2 downward", Level::V5T),
    row(0xFFF0_0000, 0xFC40_0000, "MCRR2", Level::V6),
    row(0xFFF0_0000, 0xFC50_0000, "MRRC2", Level::V6),
    // Miscellaneous instructions in the data-processing space.
    row(0x0FFF_FFF0, 0x012F_FF30, "BLX reg", Level::V5T),
    row(0x0FFF_FFF0, 0x012F_FF20, "BXJ", Level::V5TEJ),
    row(0x0FFF_0FF0, 0x016F_0F10, "CLZ", Level::V5T),
    row(0xFFF0_00F0, 0xE120_0070, "BKPT", Level::V5T),
    row(0x0FF0_0FF0, 0x0100_0050, "QADD", Level::V5TE),
    row(0x0FF0_0FF0, 0x0120_0050, "QSUB", Level::V5TE),
    row(0x0FF0_0FF0, 0x0140_0050, "QDADD", Level::V5TE),
    row(0x0FF0_0FF0, 0x0160_0050, "QDSUB", Level::V5TE),
    row(0x0FF0_0090, 0x0100_0080, "SMLAxy", Level::V5TE),
    row(0x0FF0_00B0, 0x0120_0080, "SMLAWy", Level::V5TE),
    row(0x0FF0_00B0, 0x0120_00A0, "SMULWy", Level::V5TE),
    row(0x0FF0_0090, 0x0140_0080, "SMLALxy", Level::V5TE),
    row(0x0FF0_0090, 0x0160_0080, "SMULxy", Level::V5TE),
    // An odd `Rd` is UNDEFINED for these two (A4.1.26, A4.1.102).
    row(0x0E10_10F0, 0x0000_00D0, "LDRD", Level::V5TE),
    row(0x0E10_10F0, 0x0000_00F0, "STRD", Level::V5TE),
    row(0x0FF0_0000, 0x0C40_0000, "MCRR", Level::V5TE),
    row(0x0FF0_0000, 0x0C50_0000, "MRRC", Level::V5TE),
    row(0x0FF0_00F0, 0x0040_0090, "UMAAL", Level::V6),
    row(0x0FF0_0FFF, 0x0190_0F9F, "LDREX", Level::V6),
    row(0x0FF0_0FF0, 0x0180_0F90, "STREX", Level::V6),
    row(0x0FF0_0FFF, 0x01B0_0F9F, "LDREXD", Level::V6K),
    row(0x0FF0_0FF0, 0x01A0_0F90, "STREXD", Level::V6K),
    row(0x0FF0_0FFF, 0x01D0_0F9F, "LDREXB", Level::V6K),
    row(0x0FF0_0FF0, 0x01C0_0F90, "STREXB", Level::V6K),
    row(0x0FF0_0FFF, 0x01F0_0F9F, "LDREXH", Level::V6K),
    row(0x0FF0_0FF0, 0x01E0_0F90, "STREXH", Level::V6K),
    // Media space (bits 27:25 = 011, bit 4 = 1). Specific rows first.
    row(0x0FFF_0FF0, 0x06BF_0F30, "REV", Level::V6),
    row(0x0FFF_0FF0, 0x06BF_0FB0, "REV16", Level::V6),
    row(0x0FFF_0FF0, 0x06FF_0FB0, "REVSH", Level::V6),
    row(0x0FF0_0FF0, 0x06A0_0F30, "SSAT16", Level::V6),
    row(0x0FF0_0FF0, 0x06E0_0F30, "USAT16", Level::V6),
    row(0x0FF0_0FF0, 0x0680_0FB0, "SEL", Level::V6),
    row(0x0FF0_03F0, 0x0680_0070, "SXTAB16/SXTB16", Level::V6),
    row(0x0FF0_03F0, 0x06A0_0070, "SXTAB/SXTB", Level::V6),
    row(0x0FF0_03F0, 0x06B0_0070, "SXTAH/SXTH", Level::V6),
    row(0x0FF0_03F0, 0x06C0_0070, "UXTAB16/UXTB16", Level::V6),
    row(0x0FF0_03F0, 0x06E0_0070, "UXTAB/UXTB", Level::V6),
    row(0x0FF0_03F0, 0x06F0_0070, "UXTAH/UXTH", Level::V6),
    row(0x0FF0_0070, 0x0680_0010, "PKHBT", Level::V6),
    row(0x0FF0_0070, 0x0680_0050, "PKHTB", Level::V6),
    row(0x0FE0_0030, 0x06A0_0010, "SSAT", Level::V6),
    row(0x0FE0_0030, 0x06E0_0010, "USAT", Level::V6),
    // Parallel add and subtract: prefix in bits 22:20, operation in bits 7:5. The prefix
    // values 000 and 100 and the operations 101 and 110 are rejected by
    // `simd::Prefix::from_bits` and `simd::Op::from_bits`.
    row(0x0F80_0010, PARALLEL_VALUE, "parallel add/sub", Level::V6),
    row(0x0FF0_00D0, 0x0700_0010, "SMLAD/SMUAD", Level::V6),
    row(0x0FF0_00D0, 0x0700_0050, "SMLSD/SMUSD", Level::V6),
    row(0x0FF0_00D0, 0x0740_0010, "SMLALD", Level::V6),
    row(0x0FF0_00D0, 0x0740_0050, "SMLSLD", Level::V6),
    row(0x0FF0_00D0, 0x0750_0010, "SMMLA/SMMUL", Level::V6),
    row(0x0FF0_00D0, 0x0750_00D0, "SMMLS", Level::V6),
    row(0x0FF0_00F0, 0x0780_0010, "USADA8/USAD8", Level::V6),
];

/// Thumb-state additions (16-bit words in the low half).
pub const THUMB_ROWS: &[Row] = &[
    row(0xFF87, 0x4780, "BLX reg", Level::V5T),
    row(0xF801, 0xE800, "BLX suffix", Level::V5T),
    row(0xFF00, 0xBE00, "BKPT", Level::V5T),
    row(0xFFC0, 0x4600, "CPY", Level::V6),
    row(0xFFC0, 0xB200, "SXTH", Level::V6),
    row(0xFFC0, 0xB240, "SXTB", Level::V6),
    row(0xFFC0, 0xB280, "UXTH", Level::V6),
    row(0xFFC0, 0xB2C0, "UXTB", Level::V6),
    row(0xFFC0, 0xBA00, "REV", Level::V6),
    row(0xFFC0, 0xBA40, "REV16", Level::V6),
    row(0xFFC0, 0xBAC0, "REVSH", Level::V6),
    row(0xFFF7, 0xB650, "SETEND", Level::V6),
    row(0xFFE8, 0xB660, "CPS", Level::V6),
];

fn first(rows: &'static [Row], word: u32, level: Level) -> Option<&'static Row> {
    rows.iter()
        .find(|r| r.level <= level && word & r.mask == r.value)
}

/// The added ARM-state instruction `word` encodes at `level`, if any. A word whose condition
/// field is `1111` can only match a row of the unconditional space; the parallel group is
/// matched only for its 36 allocated prefix and operation pairs.
#[must_use]
pub fn lookup_arm(word: u32, level: Level) -> Option<&'static Row> {
    let row = first(ARM_ROWS, word, level)?;
    let unconditional_row = row.mask >> 28 == 0xF && row.value >> 28 == 0xF;
    if (word >> 28 == 0xF) != unconditional_row {
        return None;
    }
    if row.value == PARALLEL_VALUE
        && (crate::simd::Prefix::from_bits(word >> 20).is_none()
            || crate::simd::Op::from_bits(word >> 5).is_none())
    {
        return None;
    }
    Some(row)
}

/// The added Thumb-state instruction `half` encodes at `level`, if any.
#[must_use]
pub fn lookup_thumb(half: u16, level: Level) -> Option<&'static Row> {
    first(THUMB_ROWS, u32::from(half), level)
}

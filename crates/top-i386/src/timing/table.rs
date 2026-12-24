// SPDX-License-Identifier: MPL-2.0
//! The clock counts of \[2, table 9-1] as data, with the printed page of each.
//!
//! A row marked `inferred` in its comment fills a cell that the data sheet
//! leaves blank (U-4727).
//!
//! The rows rely on the decoder for encodings that are not defined, and give
//! the other names of an operation the count of the first. The page is that of
//! the first printed form.

use top_x86::Width;

use super::{Case, Clocks, Row, Source, both, only, row, split};
use crate::table::Map::{One, Two};

/// A count that does not depend on the operand.
const fn n(clocks: u16) -> Clocks {
    split(clocks, clocks)
}

/// Rows of the instructions. The first that fits counts, so a special case
/// stands before the general one.
pub const INSTRUCTIONS: &[Row] = &[
    // Data transfer.
    row(
        "MOV r/m, r",
        One,
        0x88,
        0xfe,
        81,
        split(2, 2),
        split(2, 2).star(),
    ),
    row(
        "MOV r, r/m",
        One,
        0x8a,
        0xfe,
        81,
        split(2, 4),
        split(2, 4).star(),
    ),
    row(
        "MOV r/m, imm",
        One,
        0xc6,
        0xfe,
        81,
        split(2, 2),
        split(2, 2).star(),
    ),
    both("MOV r, imm", One, 0xb0, 0xf0, 81, n(2)),
    both("MOV acc, moffs", One, 0xa0, 0xfe, 81, n(4).star()),
    both("MOV moffs, acc", One, 0xa2, 0xfe, 81, n(2).star()),
    row(
        "MOV Sreg, r/m",
        One,
        0x8e,
        0xff,
        81,
        split(2, 5),
        split(22, 23),
    ),
    both("MOV r/m, Sreg", One, 0x8c, 0xff, 81, split(2, 2)),
    both("MOVSX, MOVZX", Two, 0xb6, 0xf6, 81, split(3, 6).star()),
    row(
        "PUSH r/m",
        One,
        0xff,
        0xff,
        81,
        split(5, 7).star(),
        split(7, 9).star(),
    )
    .field(6),
    row("PUSH r", One, 0x50, 0xf8, 81, n(2), n(4)),
    row("PUSH ES, CS, SS, DS", One, 0x06, 0xe7, 81, n(2), n(4)),
    row("PUSH FS, GS", Two, 0xa0, 0xf7, 81, n(2), n(4)),
    row("PUSH imm", One, 0x68, 0xfd, 81, n(2), n(4)),
    row("PUSHA", One, 0x60, 0xff, 81, n(18), n(34)),
    row("POP r/m", One, 0x8f, 0xff, 81, split(5, 7), split(7, 9)),
    both("POP r", One, 0x58, 0xf8, 81, n(6)),
    row("POP ES, SS, DS", One, 0x07, 0xe7, 81, n(7), n(25)),
    row("POP FS, GS", Two, 0xa1, 0xf7, 81, n(7), n(25)),
    row("POPA", One, 0x61, 0xff, 81, n(24), n(40)),
    both("XCHG r/m, r", One, 0x86, 0xfe, 81, split(3, 5).stars()),
    both("NOP", One, 0x90, 0xff, 92, n(3)),
    both("XCHG acc, r", One, 0x90, 0xf8, 81, n(3)),
    both("IN imm, bitmap", One, 0xe4, 0xfe, 81, n(26).star()).case(Case::Bitmap),
    row("IN imm", One, 0xe4, 0xfe, 81, n(12).star(), n(6).star()),
    both("IN DX, bitmap", One, 0xec, 0xfe, 81, n(27).star()).case(Case::Bitmap),
    row("IN DX", One, 0xec, 0xfe, 81, n(13).star(), n(7).star()),
    both("OUT imm, bitmap", One, 0xe6, 0xfe, 81, n(24).star()).case(Case::Bitmap),
    row("OUT imm", One, 0xe6, 0xfe, 81, n(10).star(), n(4).star()),
    both("OUT DX, bitmap", One, 0xee, 0xfe, 81, n(25).star()).case(Case::Bitmap),
    row("OUT DX", One, 0xee, 0xfe, 81, n(11).star(), n(5).star()),
    both("LEA", One, 0x8d, 0xff, 81, n(2)),
    // Protected mode prints a second count two clocks higher: the star gives it
    // for a doubleword offset (`inferred`).
    row("LES, LDS", One, 0xc4, 0xfe, 82, n(7).star(), n(26).star()),
    row("LSS", Two, 0xb2, 0xff, 82, n(7).star(), n(26).star()),
    row("LFS", Two, 0xb4, 0xff, 82, n(7).star(), n(29).star()),
    row("LGS", Two, 0xb5, 0xff, 82, n(7).star(), n(26).star()),
    // Flags.
    both("CLC", One, 0xf8, 0xff, 82, n(2)),
    both("STC", One, 0xf9, 0xff, 82, n(2)),
    both("CMC", One, 0xf5, 0xff, 82, n(2)),
    both("CLD", One, 0xfc, 0xff, 82, n(2)),
    // `inferred` from the 80386, \[1, p. 17-162].
    both("STD", One, 0xfd, 0xff, 82, n(2)),
    both("CLI, STI", One, 0xfa, 0xfe, 82, n(8)),
    both("CLTS", Two, 0x06, 0xff, 82, n(5)),
    both("LAHF", One, 0x9f, 0xff, 82, n(2)),
    both("SAHF", One, 0x9e, 0xff, 82, n(3)),
    both("PUSHF", One, 0x9c, 0xff, 82, n(4)),
    both("POPF", One, 0x9d, 0xff, 82, n(5)),
    // `inferred`: not in the manual, counted as `LAHF`.
    both("SALC", One, 0xd6, 0xff, 82, n(2)),
    // Arithmetic and logic.
    both("CMP r/m, r", One, 0x38, 0xfe, 83, split(2, 5).star()),
    both(
        "ADD ... XOR r/m, r",
        One,
        0x00,
        0xc6,
        82,
        split(2, 7).stars(),
    ),
    both(
        "ADD ... CMP r, r/m",
        One,
        0x02,
        0xc6,
        82,
        split(2, 6).star(),
    ),
    both("ADD ... CMP acc, imm", One, 0x04, 0xc6, 82, n(2)),
    both("CMP r/m, imm", One, 0x80, 0xfc, 83, split(2, 5).star()).field(7),
    row(
        "AND r/m, imm",
        One,
        0x80,
        0xfc,
        85,
        split(2, 7).star(),
        split(2, 7).stars(),
    )
    .field(4),
    both(
        "ADD ... XOR r/m, imm",
        One,
        0x80,
        0xfc,
        82,
        split(2, 7).stars(),
    ),
    both("TEST r/m, r", One, 0x84, 0xfe, 85, split(2, 5).star()),
    both("TEST r/m, imm", One, 0xf6, 0xfe, 85, split(2, 5).star()).fields(0b0000_0011),
    both("TEST acc, imm", One, 0xa8, 0xfe, 85, n(2)),
    both("INC r/m", One, 0xfe, 0xfe, 82, split(2, 6).stars()).field(0),
    both("DEC r/m", One, 0xfe, 0xfe, 83, split(2, 6)).field(1),
    both("INC r, DEC r", One, 0x40, 0xf0, 82, n(2)),
    both("NOT", One, 0xf6, 0xfe, 85, split(2, 6).stars()).field(2),
    both("NEG", One, 0xf6, 0xfe, 83, split(2, 6).star()).field(3),
    both("DAA, DAS, AAA, AAS", One, 0x27, 0xe7, 83, n(4)),
    both("AAD", One, 0xd5, 0xff, 84, n(19)),
    both("AAM", One, 0xd4, 0xff, 84, n(17)),
    both("CBW", One, 0x98, 0xff, 84, n(3)),
    both("CWD", One, 0x99, 0xff, 84, n(2)),
    // The unit is one step of the multiplier.
    both(
        "MUL, IMUL r/m",
        One,
        0xf6,
        0xfe,
        83,
        split(9, 12).each(1).star(),
    )
    .fields(0b0011_0000),
    both(
        "IMUL r, r/m",
        Two,
        0xaf,
        0xff,
        83,
        split(9, 12).each(1).star(),
    ),
    // Printed without a star, but the range of a doubleword in memory has the
    // two clocks of one. That a misaligned word pays too is `inferred`.
    both(
        "IMUL r, r/m, imm",
        One,
        0x69,
        0xfd,
        83,
        split(10, 11).each(1).star(),
    ),
    both("DIV byte", One, 0xf6, 0xff, 84, split(14, 17)).field(6),
    both("DIV word", One, 0xf7, 0xff, 84, split(22, 25))
        .field(6)
        .size(Width::Word),
    both("DIV dword", One, 0xf7, 0xff, 84, split(38, 43)).field(6),
    both("IDIV byte", One, 0xf6, 0xff, 84, split(19, 22)).field(7),
    both("IDIV word", One, 0xf7, 0xff, 84, split(27, 30))
        .field(7)
        .size(Width::Word),
    both("IDIV dword", One, 0xf7, 0xff, 84, split(43, 48)).field(7),
    // Shifts and bits.
    both(
        "RCL, RCR by 1 or CL",
        One,
        0xd0,
        0xfc,
        84,
        split(9, 10).star(),
    )
    .fields(0b0000_1100),
    both("RCL, RCR by imm", One, 0xc0, 0xfe, 84, split(9, 10).star()).fields(0b0000_1100),
    both("ROL ... SAR by 1", One, 0xd0, 0xfe, 84, split(3, 7).stars()),
    both("ROL ... SAR by CL", One, 0xd2, 0xfe, 84, split(3, 7).star()),
    both(
        "ROL ... SAR by imm",
        One,
        0xc0,
        0xfe,
        84,
        split(3, 7).star(),
    ),
    both("SHLD, SHRD", Two, 0xa4, 0xf6, 84, split(3, 7).stars()),
    // The unit is a bit that is clear.
    row(
        "BSF, BSR",
        Two,
        0xbc,
        0xfe,
        86,
        n(10).each(3).star(),
        n(10).each(3).stars(),
    ),
    both("BT r/m, imm", Two, 0xba, 0xff, 86, split(3, 6).star()).field(4),
    both("BT r/m, r", Two, 0xa3, 0xff, 86, split(3, 12).star()),
    both(
        "BTS, BTR, BTC r/m, imm",
        Two,
        0xba,
        0xff,
        86,
        split(6, 8).star(),
    ),
    both(
        "BTS, BTR, BTC r/m, r",
        Two,
        0xa3,
        0xe7,
        86,
        split(6, 13).star(),
    ),
    // Strings. The unit is an element.
    both("REP CMPS", One, 0xa6, 0xfe, 85, n(5).each(9).stars()).repeated(),
    both("CMPS", One, 0xa6, 0xfe, 85, n(10).star()),
    both("REP LODS", One, 0xac, 0xfe, 86, n(5).each(6).star()).repeated(),
    row("LODS", One, 0xac, 0xfe, 85, n(5), n(5).star()),
    row(
        "REP MOVS",
        One,
        0xa4,
        0xfe,
        86,
        n(7).each(4).star(),
        n(7).each(4).stars(),
    )
    .repeated(),
    row("MOVS", One, 0xa4, 0xfe, 85, n(7), n(7).stars()),
    both("REP SCAS", One, 0xae, 0xfe, 86, n(5).each(8).star()).repeated(),
    both("SCAS", One, 0xae, 0xfe, 85, n(7).star()),
    both("REP STOS", One, 0xaa, 0xfe, 86, n(5).each(5).star()).repeated(),
    both("STOS", One, 0xaa, 0xfe, 85, n(4).star()),
    both("XLAT", One, 0xd7, 0xff, 85, n(5).star()),
    // The virtual 8086 count of the repeated forms is `inferred`.
    both("REP INS, bitmap", One, 0x6c, 0xfe, 86, n(27).each(6).star())
        .repeated()
        .case(Case::Bitmap),
    row(
        "REP INS",
        One,
        0x6c,
        0xfe,
        86,
        n(13).each(6).star(),
        n(7).each(6).star(),
    )
    .repeated(),
    both("INS, bitmap", One, 0x6c, 0xfe, 85, n(29).stars()).case(Case::Bitmap),
    row("INS", One, 0x6c, 0xfe, 85, n(15), n(9).star()),
    both(
        "REP OUTS, bitmap",
        One,
        0x6e,
        0xfe,
        86,
        n(26).each(5).star(),
    )
    .repeated()
    .case(Case::Bitmap),
    row(
        "REP OUTS",
        One,
        0x6e,
        0xfe,
        86,
        n(12).each(5).star(),
        n(6).each(5).star(),
    )
    .repeated(),
    both("OUTS, bitmap", One, 0x6e, 0xfe, 85, n(28).star()).case(Case::Bitmap),
    row("OUTS", One, 0x6e, 0xfe, 85, n(14), n(8).star()),
    // Transfer of control.
    row(
        "CALL near",
        One,
        0xe8,
        0xff,
        86,
        n(7).next().star(),
        n(9).next().star(),
    ),
    // The register form has no star in protected mode, though its push is the
    // same; taken for an omission (`inferred`).
    row(
        "CALL near r/m",
        One,
        0xff,
        0xff,
        86,
        split(7, 10).next().star(),
        split(9, 12).next().star(),
    )
    .field(2),
    row(
        "CALL far",
        One,
        0x9a,
        0xff,
        86,
        n(17).next().star(),
        n(42).next().star(),
    ),
    row(
        "CALL far m",
        One,
        0xff,
        0xff,
        87,
        n(30).next(),
        n(46).next(),
    )
    .field(3),
    only("CALL gate", One, 0x9a, 0xff, 87, n(64).next()).case(Case::SameGate),
    only("CALL gate, inner", One, 0x9a, 0xff, 87, n(98).next()).case(Case::InnerGate),
    // The unit is a parameter.
    only(
        "CALL gate, inner, copy",
        One,
        0x9a,
        0xff,
        87,
        n(106).each(8).next(),
    )
    .case(Case::InnerCopy),
    only("CALL gate m", One, 0xff, 0xff, 87, n(68).next())
        .field(3)
        .case(Case::SameGate),
    only("CALL gate m, inner", One, 0xff, 0xff, 87, n(102).next())
        .field(3)
        .case(Case::InnerGate),
    only(
        "CALL gate m, inner, copy",
        One,
        0xff,
        0xff,
        87,
        n(110).each(8).next(),
    )
    .field(3)
    .case(Case::InnerCopy),
    both("JMP near, short", One, 0xe9, 0xfd, 87, n(7).next()),
    both("JMP near r/m", One, 0xff, 0xff, 87, split(9, 14).next()).field(4),
    row("JMP far", One, 0xea, 0xff, 87, n(16).next(), n(31).next()),
    row("JMP far m", One, 0xff, 0xff, 87, n(17).next(), n(31).next()).field(5),
    only("JMP gate", One, 0xea, 0xff, 87, n(53).next()).case(Case::SameGate),
    only("JMP gate m", One, 0xff, 0xff, 87, n(49).next())
        .field(5)
        .case(Case::SameGate),
    // The real-mode counts of both returns are `inferred`.
    both("RET near", One, 0xc2, 0xfe, 88, n(12).next()),
    row("RET far", One, 0xca, 0xfe, 88, n(18).next(), n(36).next()),
    only("RET far, outer", One, 0xca, 0xfe, 88, n(72)).case(Case::Outer),
    both("Jcc short, taken", One, 0x70, 0xf0, 88, n(7).next()).case(Case::Taken),
    both("Jcc short", One, 0x70, 0xf0, 88, n(3)),
    both("Jcc near, taken", Two, 0x80, 0xf0, 88, n(7).next()).case(Case::Taken),
    both("Jcc near", Two, 0x80, 0xf0, 88, n(3)),
    both("JCXZ, taken", One, 0xe3, 0xff, 89, n(9).next()).case(Case::Taken),
    both("JCXZ", One, 0xe3, 0xff, 89, n(5)),
    // `inferred` for one that falls through.
    both("LOOP, LOOPE, LOOPNE", One, 0xe0, 0xfc, 89, n(11).next()),
    both("SETcc", Two, 0x90, 0xf0, 89, split(4, 5).star()),
    both("ENTER, level 1", One, 0xc8, 0xff, 90, n(14)).case(Case::FirstLevel),
    // The unit is a level after the first.
    both("ENTER, more levels", One, 0xc8, 0xff, 90, n(17).each(8)).case(Case::Nested),
    both("ENTER, level 0", One, 0xc8, 0xff, 90, n(10)),
    both("LEAVE", One, 0xc9, 0xff, 90, n(4)),
    both("BOUND, in range", One, 0x62, 0xff, 91, n(10)),
    both("INTO, no overflow", One, 0xce, 0xff, 91, n(3)),
    row("IRET", One, 0xcf, 0xff, 92, n(24), n(42)),
    only("IRET, outer", One, 0xcf, 0xff, 92, n(86)).case(Case::Outer),
    only("IRET, to virtual 8086", One, 0xcf, 0xff, 92, n(113)).case(Case::ToVirtual),
    // Processor control.
    both("HLT", One, 0xf4, 0xff, 92, n(5)),
    both("WAIT", One, 0x9b, 0xff, 92, n(6)),
    // `inferred`: one bus cycle, that of the opcode. The data sheet refers to
    // the coprocessor, and the board has none (U-4730).
    both("ESC", One, 0xd8, 0xf8, 93, n(2)),
    both("MOV CR0, r", Two, 0x22, 0xff, 92, n(10)).field(0),
    both("MOV CR2, r", Two, 0x22, 0xff, 92, n(4)).field(2),
    both("MOV CR3, r", Two, 0x22, 0xff, 92, n(5)).field(3),
    both("MOV r, CR", Two, 0x20, 0xff, 92, n(6)),
    both("MOV DR0-3, r", Two, 0x23, 0xff, 92, n(22)).fields(0b0000_1111),
    both("MOV DR6-7, r", Two, 0x23, 0xff, 92, n(16)),
    both("MOV r, DR0-3", Two, 0x21, 0xff, 92, n(22)).fields(0b0000_1111),
    both("MOV r, DR6-7", Two, 0x21, 0xff, 92, n(14)),
    both("MOV with TR6-7", Two, 0x24, 0xfd, 92, n(12)),
    // Protection.
    only("ARPL", One, 0x63, 0xff, 93, split(20, 21).stars()),
    only("LAR", Two, 0x02, 0xff, 93, split(15, 16).star()),
    only("LSL, pages", Two, 0x03, 0xff, 93, split(25, 26).star()).case(Case::Pages),
    only("LSL, bytes", Two, 0x03, 0xff, 93, split(20, 21).star()),
    both("SGDT, SIDT", Two, 0x01, 0xff, 93, n(9).star()).fields(0b0000_0011),
    both("LGDT, LIDT", Two, 0x01, 0xff, 93, n(11).star()).fields(0b0000_1100),
    both("SMSW", Two, 0x01, 0xff, 94, split(2, 2).star()).field(4),
    row(
        "LMSW",
        Two,
        0x01,
        0xff,
        93,
        split(10, 13),
        split(10, 13).star(),
    )
    .field(6),
    only("SLDT, STR", Two, 0x00, 0xff, 94, split(2, 2).star()).fields(0b0000_0011),
    only("LLDT", Two, 0x00, 0xff, 93, split(20, 24).star()).field(2),
    only("LTR", Two, 0x00, 0xff, 93, split(23, 27).star()).field(3),
    only("VERR", Two, 0x00, 0xff, 94, split(10, 11).star()).field(4),
    only("VERW", Two, 0x00, 0xff, 94, split(15, 16).star()).field(5),
];

/// Counts of the entries into an interrupt procedure, pp. 91-92.
pub struct Entry {
    /// What causes the entry.
    pub source: Source,
    /// In real mode.
    pub real: u16,
    /// Through a gate to the same level.
    pub same: u16,
    /// Through a gate to an inner level.
    pub inner: u16,
    /// From virtual 8086 mode to level 0.
    pub from_virtual: u16,
    /// Through a task gate.
    pub tasks: Tasks,
}

/// Counts of a task switch. Rows are the old task and columns the new one: a
/// 286 task, a 386 task, virtual 8086 mode.
pub type Tasks = [[Option<u16>; 3]; 3];

/// A row of a task table with no blank cell.
const fn all(clocks: [u16; 3]) -> [Option<u16>; 3] {
    [Some(clocks[0]), Some(clocks[1]), Some(clocks[2])]
}

/// The row of a task in virtual 8086 mode, for which the table has no switch
/// to another such task.
const fn two(first: u16, second: u16) -> [Option<u16>; 3] {
    [Some(first), Some(second), None]
}

const NONE: [Option<u16>; 3] = [None; 3];

/// The entries that the table has.
pub const ENTRIES: [Entry; 4] = [
    Entry {
        source: Source::Immediate,
        real: 37,
        same: 71,
        inner: 111,
        from_virtual: 275,
        tasks: [all([438, 465, 382]), all([440, 467, 384]), two(445, 472)],
    },
    Entry {
        source: Source::Breakpoint,
        real: 33,
        same: 71,
        inner: 111,
        from_virtual: 223,
        tasks: [all([382, 409, 326]), all([384, 411, 328]), two(389, 416)],
    },
    Entry {
        source: Source::Overflow,
        real: 35,
        same: 71,
        inner: 111,
        from_virtual: 223,
        // One cell prints the name of the processor, which the editing of the
        // text has put in the place of the number 386 (`inferred`).
        tasks: [all([384, 411, 328]), all([386, 413, 329]), two(391, 418)],
    },
    Entry {
        source: Source::Bound,
        real: 44,
        same: 71,
        inner: 111,
        from_virtual: 223,
        tasks: [all([358, 388, 335]), all([368, 398, 347]), two(368, 398)],
    },
];

/// `CALL` with the selector in the instruction, p. 87. It stands in for the
/// blank cells of the other jumps and calls (`inferred`).
pub const CALL_TASK: [[u16; 3]; 2] = [[285, 310, 229], [285, 392, 309]];
/// `CALL` with the selector in memory, p. 87.
pub const CALL_TASK_MEMORY: Tasks = [NONE, [None, Some(399), None], NONE];
/// `JMP` with the selector in the instruction, p. 87.
pub const JUMP_TASK: Tasks = [NONE, [None, None, Some(395)], NONE];
/// `JMP` with the selector in memory, p. 87.
pub const JUMP_TASK_MEMORY: Tasks = [NONE, [None, Some(328), None], NONE];
/// `IRET` with `NT` set, p. 92.
pub const RETURN_TASK: Tasks = [all([285, 318, 267]), all([324, 328, 377]), NONE];

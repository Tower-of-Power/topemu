// SPDX-License-Identifier: MPL-2.0
//! Encoding of every opcode: which bytes follow it. The two maps are read
//! from \[1, appendix A]; the rules for register fields and for `LOCK` from
//! the instruction pages of \[1, chapter 17]. Cells that the manual leaves blank
//! follow the captures of \[3], taken on a 386EX.

/// Bytes that follow an opcode. `z` means a word or a doubleword, by the
/// operand size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Undefined opcode.
    Undefined,
    /// Prefix; not an instruction by itself.
    Prefix,
    /// First byte of a two-byte opcode.
    Escape,
    /// Nothing follows.
    Plain,
    /// `ModRM`.
    ModRm,
    /// `ModRM` that always names two registers: the mode field is ignored and
    /// no address bytes follow.
    Registers,
    /// `ModRM`, byte immediate.
    ModRmImm8,
    /// `ModRM`, `z` immediate.
    ModRmImmZ,
    /// `ModRM`; a byte immediate for register fields 0 and 1 only (`TEST`).
    TestImm8,
    /// `ModRM`; a `z` immediate for register fields 0 and 1 only (`TEST`).
    TestImmZ,
    /// Byte immediate or port number.
    Imm8,
    /// Word immediate, whatever the operand size.
    Imm16,
    /// `z` immediate.
    ImmZ,
    /// Word and byte immediates (`ENTER`).
    Enter,
    /// Offset of the address size.
    Offset,
    /// `z` offset and a selector.
    Far,
    /// Signed byte displacement of a jump.
    Rel8,
    /// `z` displacement of a jump.
    RelZ,
}

/// Opcode map of an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    /// One-byte opcodes.
    One,
    /// Opcodes after `0Fh`.
    Two,
}

use Form::{
    Enter as EN, Escape as ES, Far as FP, Imm8 as I8, Imm16 as IW, ImmZ as IZ, ModRm as M_,
    ModRmImm8 as M8, ModRmImmZ as MZ, Offset as OF, Plain as __, Prefix as PX, Registers as RR,
    Rel8 as J8, RelZ as JZ, TestImm8 as T8, TestImmZ as TZ, Undefined as UD,
};

/// Forms of the one-byte opcodes, sixteen per row.
pub const ONE: [Form; 256] = [
    M_, M_, M_, M_, I8, IZ, __, __, M_, M_, M_, M_, I8, IZ, __, ES, // 0x00
    M_, M_, M_, M_, I8, IZ, __, __, M_, M_, M_, M_, I8, IZ, __, __, // 0x10
    M_, M_, M_, M_, I8, IZ, PX, __, M_, M_, M_, M_, I8, IZ, PX, __, // 0x20
    M_, M_, M_, M_, I8, IZ, PX, __, M_, M_, M_, M_, I8, IZ, PX, __, // 0x30
    __, __, __, __, __, __, __, __, __, __, __, __, __, __, __, __, // 0x40
    __, __, __, __, __, __, __, __, __, __, __, __, __, __, __, __, // 0x50
    __, __, M_, M_, PX, PX, PX, PX, IZ, MZ, I8, M8, __, __, __, __, // 0x60
    J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, // 0x70
    M8, MZ, M8, M8, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, // 0x80
    __, __, __, __, __, __, __, __, __, __, FP, __, __, __, __, __, // 0x90
    OF, OF, OF, OF, __, __, __, __, I8, IZ, __, __, __, __, __, __, // 0xA0
    I8, I8, I8, I8, I8, I8, I8, I8, IZ, IZ, IZ, IZ, IZ, IZ, IZ, IZ, // 0xB0
    M8, M8, IW, __, M_, M_, M8, MZ, EN, __, IW, __, __, I8, __, __, // 0xC0
    M_, M_, M_, M_, I8, I8, __, __, M_, M_, M_, M_, M_, M_, M_, M_, // 0xD0
    J8, J8, J8, J8, I8, I8, I8, I8, JZ, JZ, FP, J8, __, __, __, __, // 0xE0
    PX, __, PX, PX, __, __, T8, TZ, __, __, __, __, __, __, M_, M_, // 0xF0
];

/// Forms of the opcodes after `0Fh`, sixteen per row.
pub const TWO: [Form; 256] = [
    M_, M_, M_, M_, UD, UD, __, __, UD, UD, UD, UD, UD, UD, UD, UD, // 0x00
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x10
    RR, RR, RR, RR, RR, UD, RR, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x20
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x30
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x40
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x50
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x60
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0x70
    JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, JZ, // 0x80
    M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, M_, // 0x90
    __, __, UD, M_, M8, M_, UD, UD, __, __, UD, M_, M8, M_, UD, M_, // 0xA0
    UD, UD, M_, M_, M_, M_, M_, M_, UD, UD, M8, M_, M_, M_, M_, M_, // 0xB0
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0xC0
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0xD0
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0xE0
    UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, UD, // 0xF0
];

/// Form of an opcode.
#[must_use]
pub const fn form(map: Map, opcode: u8) -> Form {
    match map {
        Map::One => ONE[opcode as usize],
        Map::Two => TWO[opcode as usize],
    }
}

/// Whether this register field is defined for an opcode whose `ModRM` byte
/// selects an operation or a special register. True for every opcode
/// that uses the field as a plain register.
#[must_use]
pub const fn field_defined(map: Map, opcode: u8, field: u8) -> bool {
    match (map, opcode) {
        // Segment registers; CS cannot be a destination.
        (Map::One, 0x8c) => field < 6,
        (Map::One, 0x8e) => field < 6 && field != 1,
        (Map::One, 0x8f) => field == 0,
        // MOV with an immediate.
        (Map::One, 0xc6 | 0xc7) => field == 0,
        (Map::One, 0xfe) => field < 2,
        (Map::One, 0xff) => field != 7,
        (Map::Two, 0x00) => field < 6,
        (Map::Two, 0x01) => field != 5 && field != 7,
        // Control, debug and test registers.
        (Map::Two, 0x20 | 0x22) => matches!(field, 0 | 2 | 3),
        (Map::Two, 0x21 | 0x23) => field != 4 && field != 5,
        (Map::Two, 0x24 | 0x26) => field >= 6,
        (Map::Two, 0xba) => field >= 4,
        _ => true,
    }
}

/// Whether the operand must be in memory: a register there is an undefined
/// opcode.
#[must_use]
pub const fn memory_only(map: Map, opcode: u8, field: u8) -> bool {
    match (map, opcode) {
        // BOUND, LEA, LES, LDS.
        (Map::One, 0x62 | 0x8d | 0xc4 | 0xc5) => true,
        // Far CALL and JMP.
        (Map::One, 0xff) => field == 3 || field == 5,
        // SGDT, SIDT, LGDT, LIDT.
        (Map::Two, 0x01) => field < 4,
        // LSS, LFS, LGS.
        (Map::Two, 0xb2 | 0xb4 | 0xb5) => true,
        _ => false,
    }
}

/// Whether `LOCK` is allowed before this instruction when its operand is in
/// memory. Anywhere else the prefix is an undefined opcode \[1, `LOCK`]\[2,
/// table 3.2]. \[1] also lists `BT`, but it faults in the captures of \[3].
#[must_use]
pub const fn lockable(map: Map, opcode: u8, field: u8) -> bool {
    match (map, opcode) {
        // ADD OR ADC SBB AND SUB XOR with a memory destination; CMP is out.
        (Map::One, 0x00..=0x37) => opcode & 7 < 2,
        (Map::One, 0x80..=0x83) => field != 7,
        // XCHG.
        (Map::One, 0x86 | 0x87) => true,
        // NOT and NEG.
        (Map::One, 0xf6 | 0xf7) => field == 2 || field == 3,
        // INC and DEC.
        (Map::One, 0xfe | 0xff) => field < 2,
        // BTS, BTR, BTC.
        (Map::Two, 0xab | 0xb3 | 0xbb) => true,
        (Map::Two, 0xba) => field >= 5,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_map_has_no_undefined_cell() {
        assert!(ONE.iter().all(|form| *form != Form::Undefined));
    }

    #[test]
    fn defined_cells_of_the_second_map() {
        for opcode in 0..=255u8 {
            let defined = matches!(
                opcode,
                0x00..=0x03 | 0x06 | 0x07 | 0x20..=0x24 | 0x26 | 0x80..=0x9f
                    | 0xa0 | 0xa1 | 0xa3..=0xa5 | 0xa8 | 0xa9 | 0xab..=0xad | 0xaf
                    | 0xb2..=0xb7 | 0xba..=0xbf
            );
            assert_eq!(form(Map::Two, opcode) != Form::Undefined, defined);
        }
    }

    #[test]
    fn lock_needs_a_read_modify_write_instruction() {
        assert!(lockable(Map::One, 0x01, 0) && !lockable(Map::One, 0x03, 0));
        assert!(!lockable(Map::One, 0x39, 0) && !lockable(Map::One, 0x83, 7));
        assert!(lockable(Map::Two, 0xba, 5) && !lockable(Map::Two, 0xba, 4));
        assert!(lockable(Map::Two, 0xab, 0) && !lockable(Map::Two, 0xa3, 0));
    }
}

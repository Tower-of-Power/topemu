// SPDX-License-Identifier: MPL-2.0
//! Every integer instruction, by encoding: an ordinary case, the sign
//! extension of the 32-bit forms, and the end of the range. The expected
//! values follow from the operation given on each instruction page of NEC's
//! user's manual U10504E, chapter 16.

use top_vr4300::{Exception, Registers, alu, decode};

const MIN32: u64 = 0xffff_ffff_8000_0000;
const MAX32: u64 = 0x7fff_ffff;
const MIN64: u64 = 1 << 63;
const MAX64: u64 = MIN64 - 1;
const ONES: u64 = u64::MAX;

/// Executes `word` with `left` in register 1, `right` in register 2 and the
/// result in register 3.
fn execute(word: u32, left: u64, right: u64) -> Result<u64, Exception> {
    let mut registers = Registers::default();
    registers.set(1, left);
    registers.set(2, right);
    let op = decode(word);
    let done = alu::arithmetic(&mut registers, op, word)?
        || alu::logic(&mut registers, op, word)
        || alu::shift(&mut registers, op, word);
    assert!(done, "{op:?}");
    Ok(registers.get(3))
}

#[test]
fn register_forms() {
    for (funct, name, left, right, expected) in [
        (0x20, "add", 3, 4, Ok(7)),
        (0x20, "add", ONES, 0, Ok(ONES)),
        (0x20, "add", MAX32, 1, Err(Exception::Overflow)),
        (0x20, "add", MIN32, ONES, Err(Exception::Overflow)),
        (0x21, "addu", 3, 4, Ok(7)),
        (0x21, "addu", MAX32, 1, Ok(MIN32)),
        (0x22, "sub", 3, 4, Ok(ONES)),
        (0x22, "sub", MIN32, 1, Err(Exception::Overflow)),
        (0x22, "sub", 0, MIN32, Err(Exception::Overflow)),
        (0x23, "subu", 3, 4, Ok(ONES)),
        (0x23, "subu", MIN32, 1, Ok(MAX32)),
        (0x24, "and", MIN64 | 6, MIN64 | 3, Ok(MIN64 | 2)),
        (0x25, "or", MIN64 | 6, 3, Ok(MIN64 | 7)),
        (0x26, "xor", MIN64 | 6, MIN64 | 3, Ok(5)),
        (0x27, "nor", MIN64, 1, Ok(MAX64 - 1)),
        (0x2a, "slt", ONES, 0, Ok(1)),
        (0x2a, "slt", 0, ONES, Ok(0)),
        (0x2a, "slt", MIN64, MAX64, Ok(1)),
        (0x2b, "sltu", ONES, 0, Ok(0)),
        (0x2b, "sltu", MAX64, MIN64, Ok(1)),
        (0x2b, "sltu", 5, 5, Ok(0)),
        (0x2c, "dadd", MAX32, 1, Ok(0x8000_0000)),
        (0x2c, "dadd", MAX64, 1, Err(Exception::Overflow)),
        (0x2c, "dadd", MIN64, ONES, Err(Exception::Overflow)),
        (0x2d, "daddu", MAX64, 1, Ok(MIN64)),
        (0x2d, "daddu", ONES, 1, Ok(0)),
        (0x2e, "dsub", 3, 4, Ok(ONES)),
        (0x2e, "dsub", MIN64, 1, Err(Exception::Overflow)),
        (0x2e, "dsub", 0, MIN64, Err(Exception::Overflow)),
        (0x2f, "dsubu", MIN64, 1, Ok(MAX64)),
    ] {
        let word = 1 << 21 | 2 << 16 | 3 << 11 | funct;
        let label = format!("{name} {left:#x} {right:#x}");
        assert_eq!(execute(word, left, right), expected, "{label}");
    }
}

#[test]
fn immediate_forms() {
    for (row, name, left, immediate, expected) in [
        (8, "addi", 5, 0xffff, Ok(4)),
        (8, "addi", MAX32, 1, Err(Exception::Overflow)),
        (8, "addi", MIN32, 0xffff, Err(Exception::Overflow)),
        (9, "addiu", 0, 0x8000, Ok(ONES - 0x7fff)),
        (9, "addiu", MAX32, 1, Ok(MIN32)),
        (10, "slti", ONES, 0, Ok(1)),
        (10, "slti", 0, 0xffff, Ok(0)),
        (11, "sltiu", 0, 0xffff, Ok(1)),
        (11, "sltiu", ONES, 0xffff, Ok(0)),
        (12, "andi", ONES, 0x8001, Ok(0x8001)),
        (13, "ori", MIN64, 0x8001, Ok(MIN64 | 0x8001)),
        (14, "xori", ONES, 0xffff, Ok(ONES - 0xffff)),
        (15, "lui", 0, 0x7fff, Ok(0x7fff_0000)),
        (15, "lui", 0, 0x8000, Ok(MIN32)),
        (24, "daddi", MAX32, 1, Ok(0x8000_0000)),
        (24, "daddi", MAX64, 1, Err(Exception::Overflow)),
        (24, "daddi", MIN64, 0xffff, Err(Exception::Overflow)),
        (25, "daddiu", MAX64, 1, Ok(MIN64)),
        (25, "daddiu", 0, 0xffff, Ok(ONES)),
    ] {
        let source = if row == 15 { 0 } else { 1 << 21 };
        let word = row << 26 | source | 3 << 16 | immediate;
        let label = format!("{name} {left:#x} {immediate:#x}");
        assert_eq!(execute(word, left, 0), expected, "{label}");
    }
}

#[test]
fn fixed_shifts() {
    let bits = 0x8123_4567_89ab_cdef;
    for (funct, name, amount, source, expected) in [
        (0x00, "sll", 0, 0x1234_5678_8000_0001, MIN32 | 1),
        (0x00, "sll", 31, 3, MIN32),
        (0x02, "srl", 0, ONES, ONES),
        (0x02, "srl", 31, MIN32, 1),
        (0x03, "sra", 0, 0x8000_0000, MIN32),
        (0x03, "sra", 31, MIN32, ONES),
        (0x38, "dsll", 0, bits, bits),
        (0x38, "dsll", 31, 3, 0x1_8000_0000),
        (0x3a, "dsrl", 0, bits, bits),
        (0x3a, "dsrl", 31, MIN64, 1 << 32),
        (0x3b, "dsra", 0, bits, bits),
        (0x3b, "dsra", 31, MIN64, ONES << 32),
        (0x3c, "dsll32", 0, bits, 0x89ab_cdef << 32),
        (0x3c, "dsll32", 31, 3, MIN64),
        (0x3e, "dsrl32", 0, bits, 0x8123_4567),
        (0x3e, "dsrl32", 31, MIN64, 1),
        (0x3f, "dsra32", 0, bits, 0xffff_ffff_8123_4567),
        (0x3f, "dsra32", 31, MIN64, ONES),
    ] {
        let word = 2 << 16 | 3 << 11 | amount << 6 | funct;
        let label = format!("{name} {source:#x} {amount}");
        assert_eq!(execute(word, 0, source), Ok(expected), "{label}");
    }
}

#[test]
fn variable_shifts() {
    // The 32-bit forms take five bits of the amount, the others six.
    for (funct, name, amount, source, expected) in [
        (0x04, "sllv", 31, 3, MIN32),
        (0x04, "sllv", 32, 5, 5),
        (0x06, "srlv", 31, MIN32, 1),
        (0x06, "srlv", 0x60, MIN32, MIN32),
        (0x07, "srav", 31, MIN32, ONES),
        (0x07, "srav", 36, 0x70, 7),
        (0x14, "dsllv", 63, 3, MIN64),
        (0x14, "dsllv", 64, 5, 5),
        (0x16, "dsrlv", 63, MIN64, 1),
        (0x16, "dsrlv", 0x80, MIN64, MIN64),
        (0x17, "dsrav", 63, MIN64, ONES),
        (0x17, "dsrav", 68, 0x70, 7),
    ] {
        let word = 1 << 21 | 2 << 16 | 3 << 11 | funct;
        let label = format!("{name} {source:#x} {amount}");
        assert_eq!(execute(word, amount, source), Ok(expected), "{label}");
    }
}

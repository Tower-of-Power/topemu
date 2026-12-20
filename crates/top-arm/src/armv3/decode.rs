// SPDX-License-Identifier: MPL-2.0
//! ARM60 decode and multiply timing (ARMv3 notes 1, 2 and 4).

/// Instruction families selected by opcode bits 27:20 and 7:4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Armv3Class {
    DpReg,
    DpImm,
    Mrs,
    MsrReg,
    MsrImm,
    Mul,
    Swp,
    Single,
    Block,
    Branch,
    Swi,
    Coprocessor,
    Undefined,
}

const fn classify(hi: usize, lo: usize) -> Armv3Class {
    use Armv3Class as C;
    match hi >> 5 {
        0 => match (hi, lo) {
            (0..=3, 9) => C::Mul,
            (0x10 | 0x14, 9) => C::Swp,
            (_, _) if lo & 9 == 9 => C::Undefined,
            (0x10 | 0x14, 0) => C::Mrs,
            (0x12 | 0x16, 0) => C::MsrReg,
            _ if psr_space(hi) => C::Undefined,
            _ => C::DpReg,
        },
        1 => match hi {
            0x32 | 0x36 => C::MsrImm,
            _ if psr_space(hi) => C::Undefined,
            _ => C::DpImm,
        },
        2 => C::Single,
        3 if lo & 1 == 0 => C::Single,
        3 => C::Undefined,
        4 => C::Block,
        5 => C::Branch,
        _ if hi >= 0xF0 => C::Swi,
        _ => C::Coprocessor,
    }
}

const fn psr_space(hi: usize) -> bool {
    hi & 0x19 == 0x10
}

const fn build_table() -> [Armv3Class; 4096] {
    let mut table = [Armv3Class::Undefined; 4096];
    let mut index = 0;
    while index < table.len() {
        table[index] = classify(index >> 4, index & 0xF);
        index += 1;
    }
    table
}

static TABLE: [Armv3Class; 4096] = build_table();

/// Classify an opcode without evaluating its condition or checking fixed
/// operand fields that are outside the table index.
///
/// # Panics
/// The 12-bit index always fits the 4096-entry table.
#[must_use]
pub const fn class_of(op: u32) -> Armv3Class {
    TABLE[(((op >> 16) & 0xFF0) | ((op >> 4) & 0xF)) as usize]
}

/// ARM60 internal cycles for either MUL or MLA (two multiplier bits per cycle).
#[must_use]
pub const fn booth_multiply_cycles(rs: u32) -> u32 {
    let cycles = (32 - rs.leading_zeros()) / 2 + 1;
    if cycles > 16 { 16 } else { cycles }
}

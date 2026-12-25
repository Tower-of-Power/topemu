// SPDX-License-Identifier: MPL-2.0
//! Integer instructions, branches and memory merges.
//!
//! The divide-by-zero and `SRA` rows repeat operands and results published by
//! the hardware-checked suite n64-systemtest (reference 3 of the crate
//! header). The merges are the big-endian rows of the tables on the
//! instruction pages of NEC's user's manual U10504E.

use top_vr4300::{Delay, Exception, Op, Registers, alu, branch, memory};

const fn register_form(rs: u32, rt: u32, rd: u32, sa: u32) -> u32 {
    (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6)
}

fn with(left: u64, right: u64) -> Registers {
    let mut registers = Registers::default();
    registers.set(1, left);
    registers.set(2, right);
    registers
}

#[test]
fn register_zero_stays_zero() {
    let mut registers = with(5, 6);
    assert_eq!(
        alu::arithmetic(&mut registers, Op::Addu, register_form(1, 2, 0, 0)),
        Ok(true)
    );
    assert_eq!(registers.get(0), 0);
}

#[test]
fn trapping_add_leaves_the_destination() {
    let mut registers = with(0x7fff_ffff, 1);
    registers.set(3, 99);
    let word = register_form(1, 2, 3, 0);
    assert_eq!(
        alu::arithmetic(&mut registers, Op::Add, word),
        Err(Exception::Overflow)
    );
    assert_eq!(registers.get(3), 99);
    assert_eq!(alu::arithmetic(&mut registers, Op::Addu, word), Ok(true));
    assert_eq!(registers.get(3), 0xffff_ffff_8000_0000);
}

#[test]
fn immediates_extend_by_kind() {
    let mut registers = with(0, 0);
    let word = register_form(1, 3, 0, 0) | 0x8000;
    assert!(alu::logic(&mut registers, Op::Ori, word));
    assert_eq!(registers.get(3), 0x8000);
    assert_eq!(alu::arithmetic(&mut registers, Op::Daddiu, word), Ok(true));
    assert_eq!(registers.get(3), 0xffff_ffff_ffff_8000);
    assert!(alu::logic(&mut registers, Op::Sltiu, word));
    assert_eq!(registers.get(3), 1);
    assert!(alu::logic(&mut registers, Op::Slti, word));
    assert_eq!(registers.get(3), 0);
    assert!(alu::logic(&mut registers, Op::Lui, word));
    assert_eq!(registers.get(3), 0xffff_ffff_8000_0000);
}

#[test]
fn sra_takes_bits_from_the_upper_half() {
    for (source, amount, expected) in [
        (0x0000_0000_1234_5678, 4, 0x0000_0000_0123_4567),
        (0x0000_0000_8234_5678, 0, 0xffff_ffff_8234_5678),
        (0x0123_4567_89ab_cdef, 4, 0x0000_0000_789a_bcde),
        (0x0000_0008_789a_bcde, 4, 0xffff_ffff_8789_abcd),
    ] {
        let mut registers = with(0, source);
        assert!(alu::shift(
            &mut registers,
            Op::Sra,
            register_form(0, 2, 3, amount)
        ));
        assert_eq!(registers.get(3), expected, "{source:#x} >> {amount}");
    }
}

#[test]
fn doubleword_shifts() {
    let mut registers = with(0x44, 0x8000_0000_0000_0001);
    assert!(alu::shift(
        &mut registers,
        Op::Dsra32,
        register_form(0, 2, 3, 31)
    ));
    assert_eq!(registers.get(3), u64::MAX);
    // The variable form uses six bits of the amount: 0x44 is 4.
    assert!(alu::shift(
        &mut registers,
        Op::Dsllv,
        register_form(1, 2, 3, 0)
    ));
    assert_eq!(registers.get(3), 0x10);
}

#[test]
fn divides() {
    const ONES: u64 = u64::MAX;
    let negative = 0xffff_ffff_f123_4567;
    let long = 0x0123_4567_89ab_cdef;
    let long_negative = 0xf123_4567_89ab_cdef;
    for (op, dividend, divisor, quotient, remainder) in [
        (Op::Div, 0x0123_4567, 0, ONES, 0x0123_4567),
        (Op::Div, 0, 0, ONES, 0),
        (Op::Div, negative, 0, 1, negative),
        (
            Op::Div,
            0xffff_ffff_8000_0000,
            ONES,
            0xffff_ffff_8000_0000,
            0,
        ),
        (Op::Div, ONES - 6, 2, ONES - 2, ONES),
        (Op::Divu, 0x0123_4567, 0, ONES, 0x0123_4567),
        (Op::Divu, negative, 0, ONES, negative),
        (Op::Divu, 7, 2, 3, 1),
        (Op::Ddiv, long, 0, ONES, long),
        (Op::Ddiv, long_negative, 0, 1, long_negative),
        (Op::Ddiv, 1 << 63, ONES, 1 << 63, 0),
        (Op::Ddivu, long_negative, 0, ONES, long_negative),
        (Op::Ddivu, 100, 7, 14, 2),
    ] {
        let mut registers = with(dividend, divisor);
        assert!(alu::multiply_divide(
            &mut registers,
            op,
            register_form(1, 2, 0, 0)
        ));
        assert_eq!(
            (registers.lo, registers.hi),
            (quotient, remainder),
            "{op:?} {dividend:#x} / {divisor:#x}"
        );
    }
}

#[test]
fn multiplies() {
    let minus_one = u64::MAX;
    for (op, low, high) in [
        (Op::Mult, 1, 0),
        (Op::Multu, 1, 0xffff_ffff_ffff_fffe),
        (Op::Dmult, 1, 0),
        (Op::Dmultu, 1, 0xffff_ffff_ffff_fffe),
    ] {
        let mut registers = with(minus_one, minus_one);
        assert!(alu::multiply_divide(
            &mut registers,
            op,
            register_form(1, 2, 0, 0)
        ));
        assert_eq!((registers.lo, registers.hi), (low, high), "{op:?}");
    }
}

#[test]
fn branches_arm_or_cancel_the_slot() {
    let pc = 0xffff_ffff_8000_1000;
    let word = register_form(1, 2, 0, 0) | 0xffff;
    let mut registers = with(1, 1);
    let taken = branch::evaluate(&registers, Op::Beq, word, pc).unwrap();
    // The offset counts from the delay slot: -1 word returns to the branch.
    assert_eq!((taken.taken, taken.target), (true, pc));
    assert!(branch::apply(&mut registers, taken, pc));
    assert_eq!(registers.delay, Delay::Taken);

    let mut registers = with(1, 2);
    let likely = branch::evaluate(&registers, Op::Beql, word, pc).unwrap();
    assert!(!branch::apply(&mut registers, likely, pc));
    assert_eq!(registers.delay, Delay::None);
}

#[test]
fn linking_forms_write_the_return_address() {
    let pc = 0xffff_ffff_8000_1000;
    let mut registers = with(1, 0);
    // Not taken, and the link is still written.
    let outcome = branch::evaluate(&registers, Op::Bltzal, 1 << 21, pc).unwrap();
    assert!(!outcome.taken);
    assert!(branch::apply(&mut registers, outcome, pc));
    assert_eq!(registers.get(31), pc + 8);

    let jump = branch::evaluate(&registers, Op::J, 0x40, pc).unwrap();
    assert_eq!(jump.target, 0xffff_ffff_8000_0100);
}

#[test]
fn traps_compare_as_named() {
    let registers = with(u64::MAX, 1);
    let word = register_form(1, 2, 0, 0);
    assert_eq!(
        branch::trap(&registers, Op::Tlt, word),
        Err(Exception::Trap)
    );
    assert_eq!(branch::trap(&registers, Op::Tltu, word), Ok(true));
    assert_eq!(branch::trap(&registers, Op::Addu, word), Ok(false));
}

#[test]
fn alignment_faults_by_direction() {
    assert_eq!(memory::check_alignment(Op::Lh, 2), Ok(()));
    assert_eq!(
        memory::check_alignment(Op::Lw, 2),
        Err(Exception::AddressLoad)
    );
    assert_eq!(
        memory::check_alignment(Op::Sd, 4),
        Err(Exception::AddressStore)
    );
    assert_eq!(memory::check_alignment(Op::Lwl, 3), Ok(()));
}

#[test]
fn loads_extend_by_kind() {
    assert_eq!(memory::extend(Op::Lb, 0x80), 0xffff_ffff_ffff_ff80);
    assert_eq!(memory::extend(Op::Lbu, 0x80), 0x80);
    assert_eq!(memory::extend(Op::Lh, 0x8000), 0xffff_ffff_ffff_8000);
    assert_eq!(memory::extend(Op::Lw, 0x8000_0000), 0xffff_ffff_8000_0000);
    assert_eq!(memory::extend(Op::Lwu, 0x8000_0000), 0x8000_0000);
}

// Register bytes A to H and memory bytes I to P of the manual's tables. All
// of them are below 0x80, so the sign extension of a word is zero.
const REGISTER: u64 = 0x4142_4344_4546_4748;
const WORD: u32 = 0x494a_4b4c;
const DOUBLE: u64 = 0x494a_4b4c_4d4e_4f50;

#[test]
fn word_merges() {
    let left = [0x494a_4b4c, 0x4a4b_4c48, 0x4b4c_4748, 0x4c46_4748];
    let right = [0x4546_4749, 0x4546_494a, 0x4549_4a4b, 0x494a_4b4c];
    let store_left = [0x4546_4748, 0x4945_4647, 0x494a_4546, 0x494a_4b45];
    let store_right = [0x484a_4b4c, 0x4748_4b4c, 0x4647_484c, 0x4546_4748];
    for i in 0..4usize {
        let offset = i as u64;
        assert_eq!(memory::load_word_left(offset, REGISTER, WORD), left[i]);
        assert_eq!(memory::load_word_right(offset, REGISTER, WORD), right[i]);
        assert_eq!(
            memory::store_word_left(offset, REGISTER, WORD),
            store_left[i]
        );
        assert_eq!(
            memory::store_word_right(offset, REGISTER, WORD),
            store_right[i]
        );
    }
}

#[test]
fn double_merges() {
    for at in 0..8usize {
        let offset = at as u64;
        let register = REGISTER.to_be_bytes();
        let memory_bytes = DOUBLE.to_be_bytes();
        let mut left = register;
        left[..8 - at].copy_from_slice(&memory_bytes[at..]);
        let mut right = register;
        right[7 - at..].copy_from_slice(&memory_bytes[..=at]);
        let mut store_left = memory_bytes;
        store_left[at..].copy_from_slice(&register[..8 - at]);
        let mut store_right = memory_bytes;
        store_right[..=at].copy_from_slice(&register[7 - at..]);
        assert_eq!(
            memory::load_double_left(offset, REGISTER, DOUBLE),
            u64::from_be_bytes(left)
        );
        assert_eq!(
            memory::load_double_right(offset, REGISTER, DOUBLE),
            u64::from_be_bytes(right)
        );
        assert_eq!(
            memory::store_double_left(offset, REGISTER, DOUBLE),
            u64::from_be_bytes(store_left)
        );
        assert_eq!(
            memory::store_double_right(offset, REGISTER, DOUBLE),
            u64::from_be_bytes(store_right)
        );
    }
}

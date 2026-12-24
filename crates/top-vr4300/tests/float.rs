// SPDX-License-Identifier: MPL-2.0
//! The floating-point unit, called directly. Expected results are those of
//! n64-systemtest (reference 3 of the crate header), `src/tests/cop1`, except
//! where a comment names NEC's user's manual U10504E.

use top_vr4300::branch::FCR31_CONDITION;
use top_vr4300::fpu::{self, FCR0, FCR31_FLUSH, FCR31_UNIMPLEMENTED, FCR31_WRITABLE};
use top_vr4300::{Exception, Registers, decode};

const SINGLE: u32 = 16;
const DOUBLE: u32 = 17;
const WORD: u32 = 20;
const LONG: u32 = 21;

const ADD: u32 = 0;
const SUB: u32 = 1;
const MUL: u32 = 2;
const DIV: u32 = 3;
const SQRT: u32 = 4;
const ABS: u32 = 5;
const MOV: u32 = 6;
const NEG: u32 = 7;
const CVT_S: u32 = 0x20;
const CVT_D: u32 = 0x21;
const CVT_W: u32 = 0x24;
const CVT_L: u32 = 0x25;

const NEAREST: u32 = 0;
const ZERO: u32 = 1;
const UP: u32 = 2;
const DOWN: u32 = 3;

const NONE: u32 = 0;
const INEXACT: u32 = 1;
const UNDERFLOW: u32 = 2;
const OVERFLOW: u32 = 4;
const BY_ZERO: u32 = 8;
const INVALID: u32 = 16;

/// The NaN the unit makes.
const NAN_32: u32 = 0x7fbf_ffff;
const NAN_64: u64 = 0x7ff7_ffff_ffff_ffff;
/// NaNs with the first fraction bit set and clear.
const LOUD_32: [u32; 4] = [0x7fc0_0000, 0x7fff_ffff, 0xffc0_0000, 0xffff_ffff];
const QUIET_32: [u32; 4] = [0x7f80_0001, 0x7fbf_ffff, 0xff80_0001, 0xffbf_ffff];
const LOUD_64: [u64; 2] = [0x7ff8_0000_0000_0000, u64::MAX];
const QUIET_64: [u64; 2] = [0x7ff0_0000_0000_0001, 0xfff7_ffff_ffff_ffff];
const TINY_32: [u32; 4] = [1, 0x007f_ffff, 0x8000_0001, 0x807f_ffff];
const TINY_64: [u64; 2] = [1, 0x800f_ffff_ffff_ffff];

const MIN_32: u32 = 0x0080_0000;
const SIGN_32: u32 = 1 << 31;

const fn float(format: u32, target: u32, source: u32, dest: u32, funct: u32) -> u32 {
    17 << 26 | format << 21 | target << 16 | source << 11 | dest << 6 | funct
}

/// Runs an operation on `f0` and `f2` with `f4` as destination. Returns the
/// destination, or `None` after the exception, and `FCR31`.
fn operate(format: u32, funct: u32, fcr31: u32, left: u64, right: u64) -> (Option<u64>, u32) {
    const BEFORE: u64 = 0x1234_5678_9abc_def0;
    let mut registers = Registers {
        fcr31,
        ..Registers::default()
    };
    registers.fpr[0] = left;
    registers.fpr[2] = right;
    registers.fpr[4] = BEFORE;
    let word = float(format, 2, 0, 4, funct);
    match fpu::execute(&mut registers, true, decode(word), word) {
        Ok(true) => (Some(registers.fpr[4]), registers.fcr31),
        Err(Exception::FloatingPoint) => {
            assert_eq!(registers.fpr[4], BEFORE, "the destination is kept");
            (None, registers.fcr31)
        }
        other => panic!("{other:?}"),
    }
}

/// Checks a result with its exceptions disabled and then enabled.
fn check(format: u32, funct: u32, mode: u32, operands: (u64, u64), flags: u32, expected: u64) {
    let (left, right) = operands;
    let context = format!("{format} {funct:#x} mode {mode} {left:x} {right:x}");
    for enables in [0, !flags & 31] {
        // Old cause bits go away, whatever they were.
        for causes in [0, !enables & 31] {
            let before = mode | enables << 7 | causes << 12;
            // A disabled underflow needs inexact disabled as well.
            let (value, after) = operate(format, funct, before, left, right);
            assert_eq!(value, Some(expected), "{context}");
            let mode = mode | enables << 7;
            assert_eq!(after, mode | flags << 2 | flags << 12, "{context}");
        }
    }
    if flags == NONE {
        return;
    }
    let causes = if flags == UNDERFLOW | INEXACT {
        FCR31_UNIMPLEMENTED
    } else {
        flags << 12
    };
    for enables in [flags, 31] {
        let before = mode | enables << 7;
        let (value, after) = operate(format, funct, before, left, right);
        assert_eq!(value, None, "{context}");
        assert_eq!(after, before | causes, "{context}");
    }
}

fn unimplemented(format: u32, funct: u32, mode: u32, left: u64, right: u64) {
    for enables in [0, 31 << 7] {
        let before = mode | enables;
        let (value, after) = operate(
            format,
            funct,
            before | 31 << 12 & !enables << 5,
            left,
            right,
        );
        let context = format!("{format} {funct:#x} mode {mode} {left:x} {right:x}");
        assert_eq!(value, None, "{context}");
        assert_eq!(after, before | FCR31_UNIMPLEMENTED, "{context}");
    }
}

fn single(funct: u32, mode: u32, left: f32, right: f32, flags: u32, expected: f32) {
    let operands = (u64::from(left.to_bits()), u64::from(right.to_bits()));
    let expected = u64::from(expected.to_bits());
    check(SINGLE, funct, mode, operands, flags, expected);
}

fn double(funct: u32, mode: u32, left: f64, right: f64, flags: u32, expected: f64) {
    let operands = (left.to_bits(), right.to_bits());
    check(DOUBLE, funct, mode, operands, flags, expected.to_bits());
}

#[test]
fn division() {
    single(DIV, NEAREST, 0.0, 2.0, NONE, 0.0);
    single(DIV, NEAREST, f32::MIN, -1.0, NONE, f32::MAX);
    for (mode, tenth) in [(NEAREST, 0.1), (ZERO, 0.099_999_994), (UP, 0.1)] {
        single(DIV, mode, 1.0, 10.0, INEXACT, tenth);
    }
    single(DIV, DOWN, -1.0, 10.0, INEXACT, -0.1);
    single(DIV, UP, -1.0, 10.0, INEXACT, -0.099_999_994);
    single(DIV, NEAREST, 2.0, 0.0, BY_ZERO, f32::INFINITY);
    single(DIV, NEAREST, 2.0, -0.0, BY_ZERO, f32::NEG_INFINITY);
    let overflow = OVERFLOW | INEXACT;
    single(DIV, NEAREST, f32::MAX, 0.5, overflow, f32::INFINITY);
    single(DIV, NEAREST, f32::MIN, f32::INFINITY, NONE, -0.0);
    let nan = f32::from_bits(NAN_32);
    single(DIV, NEAREST, 0.0, 0.0, INVALID, nan);
    single(DIV, NEAREST, f32::INFINITY, f32::NEG_INFINITY, INVALID, nan);
    double(DIV, NEAREST, 0.0, 0.0, INVALID, f64::from_bits(NAN_64));
}

#[test]
fn sums_and_products() {
    single(ADD, NEAREST, 1.0, 5.0, NONE, 6.0);
    single(ADD, NEAREST, f32::MIN, f32::MAX, NONE, 0.0);
    single(ADD, NEAREST, f32::MAX, 1.0, INEXACT, f32::MAX);
    let nan = f32::from_bits(NAN_32);
    single(ADD, NEAREST, f32::INFINITY, f32::NEG_INFINITY, INVALID, nan);
    single(SUB, NEAREST, f32::INFINITY, f32::INFINITY, INVALID, nan);
    single(MUL, NEAREST, -2.0, 0.0, NONE, -0.0);
    single(MUL, NEAREST, f32::INFINITY, 0.0, INVALID, nan);
    let overflow = OVERFLOW | INEXACT;
    single(
        MUL,
        NEAREST,
        f32::MIN,
        f32::MAX,
        overflow,
        f32::NEG_INFINITY,
    );
    single(MUL, NEAREST, f32::MAX, f32::MIN_POSITIVE, NONE, 3.999_999_8);
    double(ADD, NEAREST, 1.0, 5.0, NONE, 6.0);
    double(MUL, NEAREST, f64::MAX, f64::MAX, overflow, f64::INFINITY);
    // Table 8-1 of the manual: the other modes stop at the largest number.
    single(MUL, ZERO, f32::MAX, f32::MAX, overflow, f32::MAX);
    single(MUL, UP, f32::MIN, f32::MAX, overflow, f32::MIN);
}

#[test]
fn tiny_results() {
    let bits = |value: f32| u64::from(value.to_bits());
    for mode in [NEAREST, ZERO, UP, DOWN] {
        // Exact halves and an inexact quotient just below the limit.
        for (funct, right) in [(DIV, 2.0), (MUL, 0.5), (DIV, 1.000_000_1)] {
            for left in [f32::MIN_POSITIVE, -f32::MIN_POSITIVE] {
                unimplemented(SINGLE, funct, mode, bits(left), bits(right));
                let away = (left > 0.0 && mode == UP) || (left < 0.0 && mode == DOWN);
                let expected = if away { left } else { left * 0.0 };
                let flags = UNDERFLOW | INEXACT;
                // `check` enables the exceptions that are not expected.
                single(funct, mode | FCR31_FLUSH, left, right, flags, expected);
            }
        }
    }
    // The flush covers results only, never operands.
    for tiny in TINY_32 {
        let one = bits(1.0);
        for funct in [ADD, SUB, MUL, DIV] {
            unimplemented(SINGLE, funct, FCR31_FLUSH, u64::from(tiny), one);
            unimplemented(SINGLE, funct, FCR31_FLUSH, one, u64::from(tiny));
        }
    }
    let flags = UNDERFLOW | INEXACT;
    double(MUL, FCR31_FLUSH, f64::MIN_POSITIVE, 0.5, flags, 0.0);
}

#[test]
fn nan_operands() {
    let two = u64::from(2_f32.to_bits());
    let nan = u64::from(NAN_32);
    for loud in LOUD_32.map(u64::from) {
        for funct in [ADD, SUB, MUL, DIV] {
            check(SINGLE, funct, NEAREST, (two, loud), INVALID, nan);
            check(SINGLE, funct, NEAREST, (loud, two), INVALID, nan);
        }
        for funct in [SQRT, ABS, NEG] {
            check(SINGLE, funct, NEAREST, (loud, 0), INVALID, nan);
        }
        unimplemented(SINGLE, MUL, NEAREST, loud, 1);
        unimplemented(SINGLE, MUL, NEAREST, loud, u64::from(QUIET_32[0]));
    }
    for bad in QUIET_32.into_iter().chain(TINY_32).map(u64::from) {
        for funct in [ADD, SUB, MUL, DIV] {
            unimplemented(SINGLE, funct, NEAREST, two, bad);
            unimplemented(SINGLE, funct, NEAREST, bad, two);
        }
        for funct in [SQRT, ABS, NEG, CVT_D, CVT_W, CVT_L] {
            unimplemented(SINGLE, funct, NEAREST, bad, 0);
        }
    }
    for bad in QUIET_64.into_iter().chain(TINY_64) {
        for funct in [SQRT, ABS, NEG, CVT_S, CVT_W, CVT_L] {
            unimplemented(DOUBLE, funct, NEAREST, bad, 0);
        }
    }
    for loud in LOUD_64 {
        check(DOUBLE, ADD, NEAREST, (loud, 0), INVALID, NAN_64);
        check(DOUBLE, ABS, NEAREST, (loud, 0), INVALID, NAN_64);
        check(DOUBLE, CVT_S, NEAREST, (loud, 0), INVALID, nan);
    }
    let loud = u64::from(LOUD_32[0]);
    check(SINGLE, CVT_D, NEAREST, (loud, 0), INVALID, NAN_64);
}

#[test]
fn sign_and_root() {
    single(ABS, NEAREST, -0.0, 0.0, NONE, 0.0);
    single(ABS, NEAREST, f32::NEG_INFINITY, 0.0, NONE, f32::INFINITY);
    single(NEG, NEAREST, 0.0, 0.0, NONE, -0.0);
    double(NEG, NEAREST, -1.0, 0.0, NONE, 1.0);
    single(SQRT, NEAREST, -0.0, 0.0, NONE, -0.0);
    single(SQRT, NEAREST, 4.0, 0.0, NONE, 2.0);
    single(SQRT, UP, f32::MAX, 0.0, INEXACT, 1.844_674_4e19);
    let nan = f32::from_bits(NAN_32);
    single(SQRT, NEAREST, -4.0, 0.0, INVALID, nan);
}

#[test]
fn mov_copies_and_keeps_the_causes() {
    let before = 5 << 12 | 2 << 7;
    for value in [0x0123_4567_7f80_0001, 1, u64::MAX] {
        for format in [SINGLE, DOUBLE] {
            let after = operate(format, MOV, before, value, 0);
            assert_eq!(after, (Some(value), before));
        }
    }
}

#[test]
fn between_formats() {
    let narrow = |mode, value: f64, flags, expected: f32| {
        let expected = u64::from(expected.to_bits());
        let value = value.to_bits();
        check(DOUBLE, CVT_S, mode, (value, 0), flags, expected);
    };
    narrow(NEAREST, -0.0, NONE, -0.0);
    narrow(NEAREST, 4.123_456_789_123_456, INEXACT, 4.123_457);
    narrow(ZERO, 4.123_456_789_123_456, INEXACT, 4.123_456_5);
    narrow(NEAREST, f64::MAX, OVERFLOW | INEXACT, f32::INFINITY);
    // Just above the largest single: the mode decides.
    narrow(NEAREST, 3.402_823_48e38, INEXACT, f32::MAX);
    narrow(UP, 3.402_823_48e38, OVERFLOW | INEXACT, f32::INFINITY);
    // So small that no wrapped exponent can hold it.
    let tiny = f64::MIN_POSITIVE;
    unimplemented(DOUBLE, CVT_S, NEAREST, tiny.to_bits(), 0);
    let flags = UNDERFLOW | INEXACT;
    narrow(FCR31_FLUSH, tiny, flags, 0.0);
    narrow(FCR31_FLUSH | UP, tiny, flags, f32::MIN_POSITIVE);
    narrow(FCR31_FLUSH | UP, -tiny, flags, -0.0);
    narrow(FCR31_FLUSH | DOWN, -tiny, flags, -f32::MIN_POSITIVE);
    let least = (u64::from(MIN_32), 0);
    let expected = f64::from(f32::MIN_POSITIVE).to_bits();
    check(SINGLE, CVT_D, NEAREST, least, NONE, expected);
    // Conversions from a format to itself do not exist.
    unimplemented(SINGLE, CVT_S, NEAREST, u64::from(4_f32.to_bits()), 0);
    unimplemented(DOUBLE, CVT_D, NEAREST, 4_f64.to_bits(), 0);
    unimplemented(WORD, CVT_W, NEAREST, 4, 0);
    unimplemented(LONG, CVT_L, NEAREST, 4, 0);
}

#[test]
fn to_integers() {
    // (value, nearest, zero, up, down)
    for (value, results) in [
        (4.5_f64, [4_i32, 4, 5, 4]),
        (5.5, [6, 5, 6, 5]),
        (4.4, [4, 4, 5, 4]),
        (-4.4, [-4, -4, -4, -5]),
        (f64::MIN_POSITIVE, [0, 0, 1, 0]),
        (-f64::MIN_POSITIVE, [0, 0, 0, -1]),
    ] {
        for (mode, result) in (0_u32..).zip(results) {
            let operands = (value.to_bits(), 0);
            // The 32-bit result clears the upper half of the register.
            let word = u64::from(result.cast_unsigned());
            let long = i64::from(result).cast_unsigned();
            check(DOUBLE, CVT_W, mode, operands, INEXACT, word);
            check(DOUBLE, CVT_L, mode, operands, INEXACT, long);
            // The named forms ignore the mode in `FCR31`.
            check(DOUBLE, 0x0c + mode, 3 - mode, operands, INEXACT, word);
            check(DOUBLE, 0x08 + mode, 3 - mode, operands, INEXACT, long);
        }
    }
    let word = |mode, value: f64, flags, expected: i32| {
        let expected = u64::from(expected.cast_unsigned());
        check(DOUBLE, CVT_W, mode, (value.to_bits(), 0), flags, expected);
    };
    word(NEAREST, 2_147_483_647.0, NONE, i32::MAX);
    word(NEAREST, -2_147_483_648.0, NONE, i32::MIN);
    word(DOWN, 2_147_483_647.6, INEXACT, i32::MAX);
    let refuse = |funct, mode, value: f64| {
        unimplemented(DOUBLE, funct, mode, value.to_bits(), 0);
    };
    refuse(CVT_W, NEAREST, 2_147_483_647.6);
    refuse(CVT_W, UP, 2_147_483_647.4);
    refuse(CVT_W, NEAREST, -2_147_483_649.0);
    let limit = 9_007_199_254_740_992.0_f64;
    for (value, result) in [
        (limit - 1.0, (1_i64 << 53) - 1),
        (1.0 - limit, 1 - (1 << 53)),
    ] {
        let operands = (value.to_bits(), 0);
        check(
            DOUBLE,
            CVT_L,
            NEAREST,
            operands,
            NONE,
            result.cast_unsigned(),
        );
    }
    for funct in [CVT_W, CVT_L] {
        for value in [limit, -limit, f64::INFINITY, f64::NEG_INFINITY] {
            refuse(funct, NEAREST, value);
        }
        for nan in LOUD_64 {
            unimplemented(DOUBLE, funct, NEAREST, nan, 0);
        }
    }
}

#[test]
fn from_integers() {
    // The upper half of a word operand is ignored.
    let word = 0xdead_beef_0000_0000 | u64::from((-3_i32).cast_unsigned());
    let result = u64::from((-3_f32).to_bits());
    check(WORD, CVT_S, NEAREST, (word, 0), NONE, result);
    check(WORD, CVT_D, NEAREST, (word, 0), NONE, (-3_f64).to_bits());
    let value = 1_234_567_891;
    let result = |value: f32| u64::from(value.to_bits());
    check(
        WORD,
        CVT_S,
        ZERO,
        (value, 0),
        INEXACT,
        result(1_234_567_800.0),
    );
    check(
        LONG,
        CVT_S,
        NEAREST,
        (value, 0),
        INEXACT,
        result(1_234_568_000.0),
    );
    let limit = 1_i64 << 55;
    let rounded = 36_028_797_018_963_964_f64;
    let near = (limit - 3).cast_unsigned();
    check(LONG, CVT_D, NEAREST, (near, 0), INEXACT, rounded.to_bits());
    let lowest = (-limit).cast_unsigned();
    let result = (-36_028_797_018_963_968_f64).to_bits();
    check(LONG, CVT_D, NEAREST, (lowest, 0), NONE, result);
    for funct in [CVT_S, CVT_D] {
        for value in [limit, -limit - 1, i64::MAX, i64::MIN] {
            unimplemented(LONG, funct, NEAREST, value.cast_unsigned(), 0);
        }
    }
    // The integer formats have conversions only.
    unimplemented(WORD, ADD, NEAREST, 1, 1);
    unimplemented(LONG, ABS, NEAREST, 1, 1);
}

#[test]
fn compares() {
    let one = 1_f32.to_bits();
    let two = 2_f32.to_bits();
    // (left, right, unordered-equal-less)
    let ordered = [
        (one, two, 4),
        (two, one, 0),
        (0, SIGN_32, 2),
        // Subnormal operands are fine here.
        (1, 0x007f_ffff, 4),
        (0x8000_0001, 1, 4),
    ];
    for predicate in 0..16 {
        for old in [0, FCR31_CONDITION] {
            for (left, right, relation) in ordered {
                let (value, fcr31) = compare(predicate, old | 31 << 7, left, right);
                assert!(value, "{predicate}");
                let holds = predicate & relation != 0;
                assert_eq!(fcr31 & FCR31_CONDITION != 0, holds, "{predicate}");
                assert_eq!(fcr31 & !FCR31_CONDITION, 31 << 7);
            }
            for (left, right, loud) in [
                (one, LOUD_32[0], true),
                (LOUD_32[1], 1, true),
                (QUIET_32[0], LOUD_32[0], true),
                (QUIET_32[0], 0, false),
                (one, QUIET_32[3], false),
            ] {
                let flags = if loud || predicate & 8 != 0 {
                    INVALID
                } else {
                    0
                };
                let (done, fcr31) = compare(predicate, old, left, right);
                assert!(done);
                let holds = u32::from(predicate & 1 != 0) * FCR31_CONDITION;
                assert_eq!(fcr31, holds | flags << 2 | flags << 12);
                // Taken: the condition and the flags stay.
                let before = old | flags << 7;
                let (done, fcr31) = compare(predicate, before, left, right);
                if flags != 0 {
                    assert!(!done);
                    assert_eq!(fcr31, before | flags << 12);
                }
            }
        }
    }
}

/// `C.cond.S` on `f0` and `f2`: whether it completed, and `FCR31`.
fn compare(predicate: u32, fcr31: u32, left: u32, right: u32) -> (bool, u32) {
    let funct = 0x30 | predicate;
    let (value, fcr31) = operate(SINGLE, funct, fcr31, left.into(), right.into());
    (value.is_some(), fcr31)
}

/// Runs a move between `r2` and coprocessor register `index`.
fn transfer(registers: &mut Registers, full: bool, kind: u32, index: u32) -> u64 {
    let word = float(kind, 2, index, 0, 0);
    let result = fpu::execute(registers, full, decode(word), word);
    assert_eq!(result, Ok(true));
    registers.get(2)
}

const MFC1: u32 = 0;
const DMFC1: u32 = 1;
const CFC1: u32 = 2;
const MTC1: u32 = 4;
const DMTC1: u32 = 5;
const CTC1: u32 = 6;

#[test]
fn registers_in_both_modes() {
    // full_vs_half_mode.rs, `MixedMode`.
    let mut registers = Registers::default();
    let values = [
        0x0000_1111_2222_3333,
        0x4444_5555_6666_7777,
        0x8888_9999_aaaa_bbbb,
    ];
    for (index, value) in (0..).zip(values) {
        registers.set(2, value);
        transfer(&mut registers, true, DMTC1, index);
    }
    assert_eq!(transfer(&mut registers, true, MFC1, 1), 0x6666_7777);
    assert_eq!(transfer(&mut registers, false, DMFC1, 1), values[0]);
    assert_eq!(transfer(&mut registers, false, MFC1, 1), 0x1111);
    // MFC1 extends the sign.
    let extended = 0xffff_ffff_8888_9999;
    assert_eq!(transfer(&mut registers, false, MFC1, 3), extended);
    for (index, value) in [(0, 0x3333_2222), (1, 0x7777_6666), (2, 0xbbbb_aaaa)] {
        registers.set(2, value);
        transfer(&mut registers, false, MTC1, index);
    }
    let expected = [0x7777_6666_3333_2222, values[1], 0x8888_9999_bbbb_aaaa];
    assert_eq!(registers.fpr[..3], expected);
}

#[test]
fn operand_numbers_in_half_mode() {
    // full_vs_half_mode.rs: `fs` loses its lowest bit, `ft` and `fd` do not.
    let mut registers = Registers::default();
    let upper = 0x0123_4567_0000_0000;
    for (index, value) in [(28, -10_f32), (29, 10.0), (30, 16.0), (31, -16.0)] {
        registers.fpr[index] = upper | u64::from(value.to_bits());
    }
    for (dest, source, target, expected) in [(1, 29, 30, 6_f32), (2, 28, 31, -26.0)] {
        let word = float(SINGLE, target, source, dest, ADD);
        fpu::execute(&mut registers, false, decode(word), word).unwrap();
        let result = registers.fpr[dest as usize];
        assert_eq!(result, u64::from(expected.to_bits()), "upper half cleared");
    }
    let word = float(SINGLE, 0, 31, 19, MOV);
    fpu::execute(&mut registers, false, decode(word), word).unwrap();
    assert_eq!(registers.fpr[19], registers.fpr[30]);
}

#[test]
fn control_registers() {
    let mut registers = Registers::default();
    registers.set(2, 0x123);
    transfer(&mut registers, true, CTC1, 0);
    assert_eq!(transfer(&mut registers, true, CFC1, 0), u64::from(FCR0));
    // Every bit that sticks, without a cause that is also enabled.
    for value in [0xfffd_f07f_u32, 0xfffc_0fff] {
        registers.set(2, value.into());
        transfer(&mut registers, true, CTC1, 31);
        assert_eq!(registers.fcr31, value & FCR31_WRITABLE);
    }
    for (value, fires) in [
        (OVERFLOW << 12 | OVERFLOW << 7, true),
        (OVERFLOW << 12 | INEXACT << 7, false),
        (FCR31_UNIMPLEMENTED, true),
    ] {
        registers.set(2, value.into());
        let word = float(CTC1, 2, 31, 0, 0);
        let result = fpu::execute(&mut registers, true, decode(word), word);
        assert_eq!(result.is_err(), fires);
        assert_eq!(registers.fcr31, value);
    }
}

#[test]
fn reserved_encodings() {
    // cop_unusable/mod.rs: DCFC1 and DCTC1 clear every other cause bit.
    let mut registers = Registers {
        fcr31: 0x0180_007c | 31 << 12,
        ..Registers::default()
    };
    for kind in [3, 7] {
        let word = float(kind, 2, 0, 0, 0);
        let result = fpu::execute(&mut registers, true, decode(word), word);
        assert_eq!(result, Err(Exception::FloatingPoint));
        assert_eq!(registers.fcr31, 0x0180_007c | FCR31_UNIMPLEMENTED);
    }
    // The manual, figure 16-1: a branch with an unknown condition.
    let word = float(8, 4, 0, 0, 0);
    let result = fpu::execute(&mut registers, true, decode(word), word);
    assert_eq!(result, Err(Exception::ReservedInstruction));
}

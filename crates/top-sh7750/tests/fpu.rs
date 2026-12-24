// SPDX-License-Identifier: MPL-2.0
//! FPU arithmetic: results against the host in round-to-nearest, and the
//! SH-4 rules for NaN, denormals, FPSCR and traps by hand.
use top_sh7750::decode::decode;
use top_sh7750::fpu::{FpuTrap, execute_fpu};
use top_sh7750::regs::{Registers, fpscr, sr};

const NAN: u32 = 0x7FBF_FFFF;
const SIGNALLING: u32 = 0x7FC0_0000;
const INF: u32 = 0x7F80_0000;
const MINUS: u32 = 0x8000_0000;
const DENORMAL: u32 = 0x0000_0001;
const ONE: u32 = 0x3F80_0000;
const MAX: u32 = 0x7F7F_FFFF;
const MIN: u32 = 0x0080_0000;
const NAN_DOUBLE: u64 = 0x7FF7_FFFF_FFFF_FFFF;

// Rm is FR4 or DR4, Rn is FR2 or DR2.
const ADD: u16 = 0xF240;
const SUB: u16 = 0xF241;
const MUL: u16 = 0xF242;
const DIV: u16 = 0xF243;
const EQ: u16 = 0xF244;
const GT: u16 = 0xF245;
const MAC: u16 = 0xF24E;
const SQRT: u16 = 0xF26D;
const FLOAT: u16 = 0xF22D;
const TRUNCATE: u16 = 0xF23D;
const TO_DOUBLE: u16 = 0xF2AD;
const TO_SINGLE: u16 = 0xF2BD;

const I: u32 = fpscr::INEXACT;
const U: u32 = fpscr::UNDERFLOW;
const O: u32 = fpscr::OVERFLOW;
const Z: u32 = fpscr::DIVIDE_BY_ZERO;
const V: u32 = fpscr::INVALID;
const E: u32 = fpscr::FPU_ERROR;

fn regs(control: u32) -> Registers {
    let mut regs = Registers::power_on();
    regs.set_fpscr(control);
    regs
}

fn run(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    execute_fpu(regs, decode(word), word).map(|known| assert!(known, "{word:04X}"))
}

fn cause(regs: &Registers) -> u32 {
    (regs.fpscr & fpscr::CAUSE_MASK) >> fpscr::CAUSE_SHIFT
}

fn flags(regs: &Registers) -> u32 {
    (regs.fpscr & fpscr::FLAG_MASK) >> fpscr::FLAG_SHIFT
}

/// One operation on `FRn` and `FRm` in single precision: the result and the cause field.
fn single(word: u16, control: u32, n: u32, m: u32) -> (u32, u32) {
    let mut regs = regs(control);
    (regs.fr[2], regs.fr[4]) = (n, m);
    let result = run(&mut regs, word);
    assert_eq!(result.is_err(), cause(&regs) & E != 0);
    assert_eq!(flags(&regs), cause(&regs) & !E);
    (regs.fr[2], cause(&regs))
}

fn double(word: u16, n: u64, m: u64) -> (u64, u32) {
    let mut regs = regs(fpscr::PR);
    regs.set_dr(1, n);
    regs.set_dr(2, m);
    run(&mut regs, word).unwrap();
    (regs.dr(1), cause(&regs))
}

#[test]
fn single_results_match_the_host() {
    let samples = [
        0.0_f32,
        1.0,
        1.5,
        0.1,
        3.0,
        1.0e10,
        1.234_567_9e-5,
        7.0e20,
        16_777_215.0,
        0.333_333_34,
    ];
    for a in samples.into_iter().flat_map(|x| [x, -x]) {
        for b in samples.into_iter().flat_map(|x| [x, -x]) {
            let bits = |word| single(word, 0, a.to_bits(), b.to_bits()).0;
            assert_eq!(bits(ADD), (a + b).to_bits(), "{a} + {b}");
            assert_eq!(bits(SUB), (a - b).to_bits(), "{a} - {b}");
            assert_eq!(bits(MUL), (a * b).to_bits(), "{a} * {b}");
            if b.to_bits() << 1 != 0 {
                assert_eq!(bits(DIV), (a / b).to_bits(), "{a} / {b}");
            }
        }
    }
}

#[test]
fn double_results_match_the_host() {
    let samples = [0.0_f64, 1.0, 0.1, 3.0, 1.0e100, 1.234_567_9e-50, 7.0e20];
    for a in samples.into_iter().flat_map(|x| [x, -x]) {
        for b in samples.into_iter().flat_map(|x| [x, -x]) {
            let bits = |word| double(word, a.to_bits(), b.to_bits()).0;
            assert_eq!(bits(ADD), (a + b).to_bits(), "{a} + {b}");
            assert_eq!(bits(SUB), (a - b).to_bits(), "{a} - {b}");
            assert_eq!(bits(MUL), (a * b).to_bits(), "{a} * {b}");
            if b.to_bits() << 1 != 0 {
                assert_eq!(bits(DIV), (a / b).to_bits(), "{a} / {b}");
            }
        }
    }
    let two = 2.0_f64;
    assert_eq!(double(SQRT, two.to_bits(), 0), (0x3FF6_A09E_667F_3BCD, I));
}

#[test]
fn rounding_mode() {
    // 1 / 3 rounds up to nearest, down toward zero.
    let three = 0x4040_0000;
    assert_eq!(single(DIV, 0, ONE, three), (0x3EAA_AAAB, I));
    assert_eq!(single(DIV, 1, ONE, three), (0x3EAA_AAAA, I));
    assert_eq!(single(DIV, 1, ONE | MINUS, three), (0xBEAA_AAAA, I));
    // Overflow goes to infinity, or to the largest number toward zero.
    assert_eq!(single(ADD, 0, MAX, MAX), (INF, O | I));
    assert_eq!(single(ADD, 1, MAX, MAX), (MAX, O | I));
}

#[test]
fn special_operands() {
    // The bit that marks a quiet NaN elsewhere marks a signalling one here.
    for word in [ADD, SUB, MUL, DIV] {
        assert_eq!(single(word, 0, 0x7F80_0001, ONE), (NAN, 0));
        assert_eq!(single(word, 0, ONE, 0xFFBF_FFFF), (NAN, 0));
        assert_eq!(single(word, 0, ONE, SIGNALLING), (NAN, V));
        assert_eq!(double(word, NAN_DOUBLE, 0), (NAN_DOUBLE, 0));
    }
    assert_eq!(single(ADD, 0, INF, INF | MINUS), (NAN, V));
    assert_eq!(single(SUB, 0, INF, INF), (NAN, V));
    assert_eq!(single(MUL, 0, INF, 0), (NAN, V));
    assert_eq!(single(DIV, 0, 0, 0), (NAN, V));
    assert_eq!(single(DIV, 0, INF, INF), (NAN, V));
    assert_eq!(single(DIV, 0, ONE, MINUS), (INF | MINUS, Z));
    assert_eq!(single(DIV, 0, INF, MINUS), (INF | MINUS, 0));
    assert_eq!(single(SQRT, 0, ONE | MINUS, 0), (NAN, V));
    assert_eq!(single(SQRT, 0, MINUS, 0), (MINUS, 0));
    assert_eq!(double(SQRT, (-2.0_f64).to_bits(), 0), (NAN_DOUBLE, V));
}

#[test]
fn denormals_flush_with_dn() {
    let dn = fpscr::DN;
    assert_eq!(single(ADD, dn, DENORMAL, ONE), (ONE, 0));
    assert_eq!(single(ADD, dn, DENORMAL | MINUS, MINUS), (MINUS, 0));
    assert_eq!(single(DIV, dn, ONE, DENORMAL), (INF, Z));
    assert_eq!(single(SQRT, dn, DENORMAL | MINUS, 0), (MINUS, 0));
    // Half of the smallest normal number, exact, still flushes.
    let half = 0x3F00_0000;
    assert_eq!(single(MUL, dn, MIN | MINUS, half), (MINUS, U | I));
    assert_eq!(single(MUL, 0, MIN | MINUS, half), (0x8040_0000, 0));
    // An inexact denormal reports underflow without DN too.
    assert_eq!(single(MUL, 0, MIN | 1, half), (0x0040_0000, U | I));
}

#[test]
fn denormals_are_an_error_without_dn() {
    for word in [ADD, SUB, MUL, DIV] {
        assert_eq!(single(word, 0, DENORMAL, ONE), (DENORMAL, E));
        assert_eq!(single(word, 0, ONE, DENORMAL), (ONE, E));
        assert_eq!(single(word, 0, INF, DENORMAL), (INF, E));
        // A NaN goes first.
        assert_eq!(single(word, 0, DENORMAL, NAN), (NAN, 0));
        assert_eq!(single(word, 0, DENORMAL, SIGNALLING), (NAN, V));
    }
    assert_eq!(single(DIV, 0, DENORMAL, 0), (INF, Z));
    assert_eq!(single(SQRT, 0, DENORMAL, 0), (DENORMAL, E));
    assert_eq!(single(SQRT, 0, DENORMAL | MINUS, 0), (NAN, V));
}

/// FR0 × FR4 + FR2.
fn mac(control: u32, a: u32, c: u32, b: u32) -> (u32, u32) {
    let mut regs = regs(control);
    (regs.fr[0], regs.fr[4], regs.fr[2]) = (a, c, b);
    let _ = run(&mut regs, MAC);
    (regs.fr[2], cause(&regs))
}

#[test]
fn multiply_add() {
    // (1 + 2^-12)^2 - (1 + 2^-11) is 2^-24 only when rounded once.
    let (x, y) = (0x3F80_0800, 0xBF80_1000);
    assert_eq!(mac(0, x, x, y), (0x3380_0000, 0));
    // Order of the checks.
    assert_eq!(mac(0, NAN, DENORMAL, ONE), (NAN, 0));
    assert_eq!(mac(0, ONE, DENORMAL, NAN), (NAN, E));
    assert_eq!(mac(0, ONE, DENORMAL, SIGNALLING), (NAN, V));
    assert_eq!(mac(0, INF, 0, DENORMAL), (NAN, V));
    assert_eq!(mac(0, INF, 0, NAN), (NAN, V));
    assert_eq!(mac(0, ONE, ONE, DENORMAL), (DENORMAL, E));
    assert_eq!(mac(0, INF, ONE, INF | MINUS), (NAN, V));
    assert_eq!(mac(0, 0, MINUS, MINUS), (MINUS, 0));
}

#[test]
fn compares() {
    let compare = |word, control, n: u32, m: u32| {
        let mut regs = regs(control);
        regs.sr |= sr::T;
        (regs.fr[2], regs.fr[4]) = (n, m);
        run(&mut regs, word).unwrap();
        (regs.sr & sr::T != 0, cause(&regs))
    };
    for (n, m, equal, greater) in [
        (ONE, ONE, true, false),
        (ONE, ONE | MINUS, false, true),
        (ONE | MINUS, ONE, false, false),
        (0, MINUS, true, false),
        (INF, MAX, false, true),
        (DENORMAL, 0, false, true),
    ] {
        assert_eq!(compare(EQ, 0, n, m), (equal, 0));
        assert_eq!(compare(GT, 0, n, m), (greater, 0));
    }
    assert_eq!(compare(EQ, fpscr::DN, DENORMAL, 0), (true, 0));
    assert_eq!(compare(EQ, 0, NAN, NAN), (false, 0));
    assert_eq!(compare(GT, 0, NAN, ONE), (false, V));
    assert_eq!(compare(EQ, 0, SIGNALLING, ONE), (false, V));
}

#[test]
fn integer_conversions() {
    let truncate = |control, bits: u64| {
        let mut regs = regs(control);
        regs.set_dr(1, bits);
        run(&mut regs, TRUNCATE).unwrap();
        (regs.fpul, cause(&regs))
    };
    let single = |value: f32| truncate(0, u64::from(value.to_bits()) << 32);
    assert_eq!(single(-1.9), (0xFFFF_FFFF, 0));
    assert_eq!(single(2_147_483_520.0), (0x7FFF_FF80, 0));
    assert_eq!(single(2_147_483_648.0), (0x7FFF_FFFF, V));
    assert_eq!(single(-2_147_483_648.0), (0x8000_0000, 0));
    assert_eq!(single(-3.0e9), (0x8000_0000, V));
    assert_eq!(truncate(0, u64::from(NAN) << 32), (0x8000_0000, V));
    assert_eq!(truncate(0, u64::from(DENORMAL) << 32), (0, 0));
    let double = |value: f64| truncate(fpscr::PR, value.to_bits());
    assert_eq!(double(-2_147_483_648.5), (0x8000_0000, 0));
    assert_eq!(double(-2_147_483_649.0), (0x8000_0000, V));
    assert_eq!(double(2_147_483_647.9), (0x7FFF_FFFF, 0));

    // FLOAT: 2^24 + 1 needs 25 bits.
    let mut regs = regs(0);
    regs.fpul = 0x0100_0001;
    run(&mut regs, FLOAT).unwrap();
    assert_eq!((regs.fr[2], cause(&regs)), (0x4B80_0000, I));
    regs.set_fpscr(fpscr::PR);
    regs.fpul = 0x8000_0001;
    run(&mut regs, FLOAT).unwrap();
    assert_eq!(regs.dr(1), (-2_147_483_647.0_f64).to_bits());
    assert_eq!(cause(&regs), 0);
}

#[test]
fn precision_conversions() {
    let mut regs = regs(fpscr::PR);
    regs.fpul = 1.5_f32.to_bits();
    run(&mut regs, TO_DOUBLE).unwrap();
    assert_eq!(regs.dr(1), 1.5_f64.to_bits());
    regs.fpul = SIGNALLING;
    run(&mut regs, TO_DOUBLE).unwrap();
    assert_eq!((regs.dr(1), cause(&regs)), (NAN_DOUBLE, V));
    regs.fpul = DENORMAL;
    assert_eq!(run(&mut regs, TO_DOUBLE), Err(FpuTrap));
    assert_eq!((regs.dr(1), cause(&regs)), (NAN_DOUBLE, E));

    for (value, expected, reported) in [
        (0.1_f64.to_bits(), 0.1_f32.to_bits(), I),
        (1.0e300_f64.to_bits(), INF, O | I),
        (1.0e-300_f64.to_bits(), 0, U | I),
        (NAN_DOUBLE, NAN, 0),
        (0x7FF8_0000_0000_0000, NAN, V),
    ] {
        regs.set_dr(1, value);
        run(&mut regs, TO_SINGLE).unwrap();
        assert_eq!((regs.fpul, cause(&regs)), (expected, reported));
    }
}

/// Runs `word` with one enable bit; returns whether it trapped.
fn traps(word: u16, enable: u32, n: u32, m: u32) -> bool {
    let mut regs = regs(enable << fpscr::ENABLE_SHIFT);
    (regs.fr[2], regs.fr[4]) = (n, m);
    let trapped = run(&mut regs, word).is_err();
    if trapped {
        assert_eq!(regs.fr[2], n, "the destination is kept");
    }
    trapped
}

#[test]
fn enabled_exceptions_trap() {
    assert!(traps(ADD, V, INF, INF | MINUS));
    assert!(!traps(ADD, Z, INF, INF | MINUS));
    assert!(traps(DIV, Z, ONE, 0));
    // Inexact enabled traps exact sums of normal numbers too, not of zero.
    assert!(traps(ADD, I, ONE, ONE));
    assert!(!traps(ADD, I, ONE, 0));
    assert!(!traps(EQ, I, ONE, ONE));
    // Exponent ranges: FE for a sum of one sign, FE for a product.
    let big = 0x7F00_0000;
    assert!(traps(ADD, O, big, ONE));
    assert!(!traps(ADD, O, big, ONE | MINUS));
    assert!(traps(SUB, O, big, ONE | MINUS));
    assert!(!traps(ADD, O, 0x7E80_0000, ONE));
    assert!(traps(MUL, O, big, ONE));
    assert!(!traps(MUL, O, 0x7E80_0000, ONE));
    // 18 for a difference, 0 for a product, 1 for a quotient.
    assert!(traps(ADD, U, 0x0C00_0000, 0x8C00_0000));
    assert!(!traps(ADD, U, 0x0C80_0000, 0x8C00_0000));
    assert!(traps(MUL, U, MIN, 0x3F00_0000));
    assert!(!traps(MUL, U, MIN, ONE));
    assert!(traps(DIV, U, MIN, ONE));
    assert!(!traps(DIV, U, 0x0100_0000, ONE));
}

#[test]
fn flags_are_sticky_and_causes_are_not() {
    let mut regs = regs(0);
    (regs.fr[2], regs.fr[4]) = (ONE, 0);
    run(&mut regs, DIV).unwrap();
    (regs.fr[2], regs.fr[4]) = (ONE, ONE);
    run(&mut regs, ADD).unwrap();
    assert_eq!((cause(&regs), flags(&regs)), (0, Z));
    // A trapped compare keeps T.
    regs.fpscr |= V << fpscr::ENABLE_SHIFT;
    regs.fr[2] = SIGNALLING;
    regs.sr |= sr::T;
    assert_eq!(run(&mut regs, EQ), Err(FpuTrap));
    assert_eq!((regs.sr & sr::T, flags(&regs)), (1, Z | V));
}

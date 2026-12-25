// SPDX-License-Identifier: MPL-2.0
//! FIPR, FTRV, FSRRA and FSCA against the rules and error limits of section 6.6
//! of the hardware manual, with the host's arithmetic as the exact result.
use top_sh7750::decode::decode;
use top_sh7750::fpu::{FpuTrap, execute_fpu};
use top_sh7750::regs::{Registers, fpscr};

const NAN: u32 = 0x7FBF_FFFF;
const SIGNALLING: u32 = 0x7FC0_0000;
const INF: u32 = 0x7F80_0000;
const MINUS: u32 = 0x8000_0000;
const ONE: u32 = 0x3F80_0000;

/// FIPR FV4,FV0.
const FIPR: u16 = 0xF1ED;
/// FTRV XMTRX,FV4.
const FTRV: u16 = 0xF5FD;
/// FSRRA FR3.
const FSRRA: u16 = 0xF37D;
/// FSCA FPUL,DR2.
const FSCA: u16 = 0xF2FD;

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

/// The inner product of two vectors: result and cause field.
fn inner(control: u32, a: [u32; 4], b: [u32; 4]) -> (u32, u32) {
    let mut regs = regs(control);
    regs.fr[..4].copy_from_slice(&a);
    regs.fr[4..8].copy_from_slice(&b);
    run(&mut regs, FIPR).unwrap();
    assert_eq!(regs.fr[..3], a[..3]);
    (regs.fr[3], cause(&regs))
}

/// A sequence of numbers with exponents near zero.
fn numbers() -> impl Iterator<Item = f32> {
    let mut state = 0x1234_5678_u32;
    std::iter::repeat_with(move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f32::from_bits(state & 0x807F_FFFF | (120 + (state >> 23) % 16) << 23)
    })
}

/// The documented limit of §6.6.1 for normal numbers.
fn limit(products: [f64; 4], result: f64) -> f64 {
    let largest = products.into_iter().map(f64::abs).fold(0.0, f64::max);
    (largest + result.abs()) * 2f64.powi(-23)
}

#[test]
fn inner_products_stay_within_the_documented_error() {
    let mut numbers = numbers();
    let mut vector = || [(); 4].map(|()| numbers.next().unwrap());
    for _ in 0..20_000 {
        let (a, b) = (vector(), vector());
        let products = [0, 1, 2, 3].map(|n| f64::from(a[n]) * f64::from(b[n]));
        let exact: f64 = products.iter().sum();
        let (found, cause) = inner(0, a.map(f32::to_bits), b.map(f32::to_bits));
        let found = f64::from(f32::from_bits(found));
        assert!(
            (found - exact).abs() <= limit(products, exact),
            "{a:?} {b:?}"
        );
        assert_eq!(cause, I);
    }
}

#[test]
fn small_whole_numbers_are_exact() {
    let vector = |values: [f32; 4]| values.map(f32::to_bits);
    let (a, b) = (vector([1.0, 2.0, 3.0, 4.0]), vector([5.0, -6.0, 7.0, -8.0]));
    assert_eq!(inner(0, a, b), ((-18.0_f32).to_bits(), I));
}

/// The example of §6.7.2. The third product, about -4, is lost between two
/// that cancel out.
#[test]
fn the_example_of_the_manual() {
    let a = [0xFF7E_F631, 0x8000_0000, 0x8087_F451, 0x7F7E_F631];
    let b = [0x7F7E_F631, 0x0087_F451, 0x7F7E_F631, 0x7F7E_F631];
    assert_eq!(inner(0x0004_0001, a, b).0, 0);
}

#[test]
fn special_operands_of_an_inner_product() {
    let with = |a: [u32; 2], b: [u32; 2]| inner(0, [a[0], a[1], ONE, ONE], [b[0], b[1], ONE, ONE]);
    assert_eq!(with([SIGNALLING, ONE], [ONE, ONE]), (NAN, V | I));
    assert_eq!(with([INF, ONE], [0, ONE]), (NAN, V | I));
    assert_eq!(with([INF, INF], [ONE, ONE | MINUS]), (NAN, V | I));
    assert_eq!(with([NAN, INF], [ONE, ONE]), (NAN, I));
    assert_eq!(with([INF, INF], [ONE, INF]), (INF, I));
    assert_eq!(with([INF | MINUS, ONE], [ONE, ONE]), (INF | MINUS, I));
    // Zeros and an overflow.
    assert_eq!(inner(0, [0; 4], [ONE; 4]), (0, I));
    assert_eq!(inner(0, [MINUS; 4], [ONE; 4]), (MINUS, I));
    assert_eq!(inner(0, [0x7F00_0000; 4], [ONE; 4]), (INF, O | I));
    assert_eq!(inner(1, [0x7F00_0000; 4], [ONE; 4]), (0x7F7F_FFFF, O | I));
    // A denormal counts with DN clear.
    assert_eq!(inner(0, [4, 0, 0, 0], [ONE; 4]), (4, I));
    assert_eq!(inner(fpscr::DN, [4, 0, 0, 0], [ONE; 4]), (0, I));
}

#[test]
fn a_matrix_works_by_columns() {
    let mut regs = regs(0);
    for (n, entry) in (1_u16..).zip(&mut regs.xf) {
        *entry = f32::from(n).to_bits();
    }
    regs.fr[4..8].copy_from_slice(&[1.0_f32, 10.0, 100.0, 1000.0].map(f32::to_bits));
    let before = regs.xf;
    run(&mut regs, FTRV).unwrap();
    // Row 0 is 1, 5, 9, 13.
    let expected = [13951.0_f32, 15062.0, 16173.0, 17284.0].map(f32::to_bits);
    assert_eq!(regs.fr[4..8], expected);
    assert_eq!((regs.xf, cause(&regs)), (before, I));
}

#[test]
fn traps() {
    let trapped = |word: u16, enable: u32, value: u32| {
        let mut regs = regs(enable << fpscr::ENABLE_SHIFT);
        regs.fr = [value; 16];
        let trapped = run(&mut regs, word).is_err();
        assert!(!trapped || regs.fr == [value; 16]);
        trapped
    };
    for (enable, vector, matrix) in [(Z, false, false), (V, false, true), (O, false, true)] {
        assert_eq!(trapped(FIPR, enable, ONE), vector);
        assert_eq!(trapped(FTRV, enable, ONE), matrix);
    }
    for enable in [U, I] {
        assert!(trapped(FIPR, enable, ONE) && trapped(FTRV, enable, ONE));
    }
    assert!(trapped(FIPR, V, SIGNALLING));
    // 2^63 squared has the biased exponent FD, 2^62 squared FB.
    assert!(trapped(FIPR, O, 0x5F00_0000));
    assert!(!trapped(FIPR, O, 0x5E80_0000));
    assert!(trapped(FSRRA, I, ONE) && trapped(FSCA, I, ONE));
    assert!(trapped(FSRRA, Z, 0) && !trapped(FSRRA, I, 0));
}

/// FSRRA of one number: result and cause field.
fn inverse_root(control: u32, value: u32) -> (u32, u32) {
    let mut regs = regs(control);
    regs.fr[3] = value;
    let result = run(&mut regs, FSRRA);
    assert_eq!(result.is_err(), cause(&regs) & E != 0);
    (regs.fr[3], cause(&regs))
}

#[test]
fn inverse_square_roots() {
    for (value, expected) in [
        (1.0_f32, 1.0_f32),
        (4.0, 0.5),
        (0.25, 2.0),
        (65536.0, 0.003_906_25),
    ] {
        assert_eq!(inverse_root(0, value.to_bits()), (expected.to_bits(), I));
    }
    for value in numbers().map(f32::abs).take(20_000) {
        let exact = 1.0 / f64::from(value).sqrt();
        let found = f64::from(f32::from_bits(inverse_root(0, value.to_bits()).0));
        assert!((found - exact).abs() <= exact * 2f64.powi(-24), "{value}");
    }
}

#[test]
fn special_operands_of_an_inverse_square_root() {
    assert_eq!(inverse_root(0, 0), (INF, Z));
    assert_eq!(inverse_root(0, MINUS), (INF | MINUS, Z));
    assert_eq!(inverse_root(0, INF), (0, 0));
    assert_eq!(inverse_root(0, INF | MINUS), (NAN, V));
    assert_eq!(inverse_root(0, ONE | MINUS), (NAN, V));
    assert_eq!(inverse_root(0, SIGNALLING), (NAN, V));
    assert_eq!(inverse_root(0, NAN), (NAN, 0));
    assert_eq!(inverse_root(0, 1), (1, E));
    assert_eq!(inverse_root(0, 1 | MINUS), (NAN, V));
    assert_eq!(inverse_root(fpscr::DN, 1), (INF, Z));
}

/// Every angle, against the host. The limit is the spacing of the numbers
/// below one, halved: a sixteenth of the documented error.
#[test]
fn sine_and_cosine_of_every_angle() {
    let mut regs = regs(0);
    for angle in 0..0x1_0000_u32 {
        regs.fpul = 0xABCD_0000 | angle;
        run(&mut regs, FSCA).unwrap();
        let radians = f64::from(angle) * std::f64::consts::TAU / 65536.0;
        for (found, exact) in [(regs.fr[2], radians.sin()), (regs.fr[3], radians.cos())] {
            let found = f64::from(f32::from_bits(found));
            assert!((found - exact).abs() <= 2f64.powi(-25), "{angle:04X}");
        }
    }
    assert_eq!(cause(&regs), I);
}

#[test]
fn sine_and_cosine_of_the_quarters() {
    let mut regs = regs(0);
    for (angle, sine, cosine) in [
        (0, 0, ONE),
        (0x4000, ONE, 0),
        (0x8000, 0, ONE | MINUS),
        (0xC000, ONE | MINUS, 0),
    ] {
        regs.fpul = angle;
        run(&mut regs, FSCA).unwrap();
        assert_eq!(regs.fr[2..4], [sine, cosine], "{angle:04X}");
    }
}

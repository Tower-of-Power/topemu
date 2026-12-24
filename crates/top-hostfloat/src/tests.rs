// SPDX-License-Identifier: MPL-2.0
//! The proof of ADR-0068 section 2.4: every case through `top-softfloat` and through the types,
//! compared by bits, and one digest that every host and build has to reach.
//!
//! The chosen path and the soft path run the same cases, so on a proven host both are tested.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "test operands are cut out of random words on purpose"
)]

use core::cmp::Ordering;
use core::fmt::Debug;
use std::vec::Vec;
use std::{format, println, thread};

use top_softfloat::{Class, Env, F32, F64, Flags, Float, NanRule, Rounding, ToInt};

use crate::{H32, H64, soft};

/// Over the results of [`all_cases`], in its order.
const DIGEST: u64 = 0x4cae_be48_bbed_60b2;
const RANDOM_CASES: usize = 1_000_000;

const ORACLE: Env = Env {
    rounding: Rounding::Nearest,
    nan: NanRule {
        quiet_bit: true,
        propagate: false,
    },
    tiny_after_rounding: false,
    wrap_overflow: false,
    wrap_underflow: false,
};

/// What the cases need of a type under test.
trait Number: Copy + PartialOrd {
    type Bits: Float + Debug;
    type Other: Number;
    fn of(bits: Self::Bits) -> Self;
    fn raw(self) -> Self::Bits;
    fn not_a_number(self) -> bool;
    fn plus(self, other: Self) -> Self;
    fn minus(self, other: Self) -> Self;
    fn times(self, other: Self) -> Self;
    fn over(self, other: Self) -> Self;
    fn of_i32(value: i32) -> Self;
    fn of_i64(value: i64) -> Self;
    fn as_i32(self) -> i32;
    fn as_i64(self) -> i64;
    fn convert(self) -> Self::Other;
}

macro_rules! under_test {
    ($name:path, $other:path, $format:ident, $convert:ident, $add:expr, $sub:expr, $mul:expr, $div:expr) => {
        impl Number for $name {
            type Bits = $format;
            type Other = $other;
            fn of(bits: $format) -> Self {
                Self::from_bits(bits.0)
            }
            fn raw(self) -> $format {
                $format(self.bits())
            }
            fn not_a_number(self) -> bool {
                self.is_nan()
            }
            fn plus(self, other: Self) -> Self {
                $add(self, other)
            }
            fn minus(self, other: Self) -> Self {
                $sub(self, other)
            }
            fn times(self, other: Self) -> Self {
                $mul(self, other)
            }
            fn over(self, other: Self) -> Self {
                $div(self, other)
            }
            fn of_i32(value: i32) -> Self {
                Self::from_i32(value)
            }
            fn of_i64(value: i64) -> Self {
                Self::from_i64(value)
            }
            fn as_i32(self) -> i32 {
                self.to_i32()
            }
            fn as_i64(self) -> i64 {
                self.to_i64()
            }
            fn convert(self) -> $other {
                self.$convert()
            }
        }
    };
}

macro_rules! soft_under_test {
    ($name:path, $other:path, $format:ident, $convert:ident) => {
        under_test!(
            $name,
            $other,
            $format,
            $convert,
            <$name>::add,
            <$name>::sub,
            <$name>::mul,
            <$name>::div
        );
    };
}

macro_rules! public_under_test {
    ($name:path, $other:path, $format:ident, $convert:ident) => {
        under_test!(
            $name,
            $other,
            $format,
            $convert,
            |a, b| a + b,
            |a, b| a - b,
            |a, b| a * b,
            |a, b| a / b
        );
    };
}

public_under_test!(H32, H64, F32, widen);
public_under_test!(H64, H32, F64, narrow);
soft_under_test!(soft::Single, soft::Double, F32, widen);
soft_under_test!(soft::Double, soft::Single, F64, narrow);

/// `SplitMix64`, from a fixed seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    /// A normal number with an unbiased exponent in `low..high` and any sign.
    fn normal<F: Float>(&mut self, low: i64, high: i64) -> F {
        let exponent = low + self.below((high - low) as u64) as i64;
        let fraction = self.next() & fraction_mask::<F>();
        let sign = self.next() >> 63 << (F::FRACTION + F::EXPONENT);
        F::from_raw(sign | power::<F>(exponent) | fraction)
    }

    /// Any bits, or a number of a size near one, so that operands interact.
    fn operand<F: Float>(&mut self) -> F {
        if self.next() & 1 == 0 {
            F::from_raw(self.next() & magnitude_mask::<F>() | self.next() & sign_bit::<F>())
        } else {
            self.normal(-32, 32)
        }
    }
}

fn fraction_mask<F: Float>() -> u64 {
    (1 << F::FRACTION) - 1
}

fn sign_bit<F: Float>() -> u64 {
    1 << (F::FRACTION + F::EXPONENT)
}

fn magnitude_mask<F: Float>() -> u64 {
    sign_bit::<F>() - 1
}

fn bias<F: Float>() -> i64 {
    (1 << (F::EXPONENT - 1)) - 1
}

/// The encoding of two to the power of `exponent`, a normal number.
fn power<F: Float>(exponent: i64) -> u64 {
    ((exponent + bias::<F>()) as u64) << F::FRACTION
}

fn infinity<F: Float>() -> u64 {
    ((1 << F::EXPONENT) - 1) << F::FRACTION
}

/// Compares with the oracle and folds every result into a digest (FNV-1a over 64-bit words).
struct Proof {
    digest: u64,
    cases: u64,
}

impl Proof {
    fn new() -> Self {
        Self {
            digest: 0xcbf2_9ce4_8422_2325,
            cases: 0,
        }
    }

    fn word(&mut self, value: u64) {
        self.digest = (self.digest ^ value).wrapping_mul(0x0100_0000_01b3);
        self.digest ^= self.digest >> 32;
        self.cases += 1;
    }

    fn number<F: Float + Debug>(&mut self, name: &str, operands: &dyn Debug, ours: F, oracle: F) {
        assert_eq!(ours, oracle, "{name} {operands:x?}");
        self.word(ours.raw());
    }

    fn add<N: Number>(&mut self, a: N::Bits, b: N::Bits) {
        let ours = N::of(a).plus(N::of(b)).raw();
        self.number("add", &(a, b), ours, ORACLE.add(a, b).0);
    }

    fn sub<N: Number>(&mut self, a: N::Bits, b: N::Bits) {
        let ours = N::of(a).minus(N::of(b)).raw();
        self.number("sub", &(a, b), ours, ORACLE.sub(a, b).0);
    }

    fn mul<N: Number>(&mut self, a: N::Bits, b: N::Bits) {
        let ours = N::of(a).times(N::of(b)).raw();
        self.number("mul", &(a, b), ours, ORACLE.mul(a, b).0);
    }

    fn div<N: Number>(&mut self, a: N::Bits, b: N::Bits) {
        let ours = N::of(a).over(N::of(b)).raw();
        self.number("div", &(a, b), ours, ORACLE.div(a, b).0);
    }

    fn compare<N: Number>(&mut self, a: N::Bits, b: N::Bits) {
        let oracle = ORACLE.compare(a, b, false).0;
        let (x, y) = (N::of(a), N::of(b));
        assert_eq!(x.partial_cmp(&y), oracle, "compare {a:x?} {b:x?}");
        let ours = (x == y, x < y, x <= y, x > y, x >= y);
        let expected = (
            oracle == Some(Ordering::Equal),
            oracle == Some(Ordering::Less),
            oracle.is_some_and(Ordering::is_le),
            oracle == Some(Ordering::Greater),
            oracle.is_some_and(Ordering::is_ge),
        );
        assert_eq!(ours, expected, "compare {a:x?} {b:x?}");
        self.word(oracle.map_or(3, |order| u64::from(order as i8 as u8)));
    }

    fn operations<N: Number>(&mut self, a: N::Bits, b: N::Bits) {
        self.add::<N>(a, b);
        self.sub::<N>(a, b);
        self.mul::<N>(a, b);
        self.div::<N>(a, b);
        self.compare::<N>(a, b);
    }

    fn convert_integer<N: Number>(&mut self, value: i64) {
        self.number(
            "from i64",
            &value,
            N::of_i64(value).raw(),
            ORACLE.from_signed(value).0,
        );
        let value = value as i32;
        self.number(
            "from i32",
            &value,
            N::of_i32(value).raw(),
            ORACLE.from_signed(i64::from(value)).0,
        );
    }

    fn cut_to_integer<N: Number>(&mut self, a: N::Bits) {
        let cut = ORACLE.with_rounding(Rounding::Zero);
        let expected = |width: u32| {
            let high = i64::MAX >> (64 - width);
            match cut.to_signed(a, width).0 {
                ToInt::Value(value) => value,
                ToInt::OutOfRange { negative } => {
                    if negative {
                        -high - 1
                    } else {
                        high
                    }
                }
                ToInt::Nan => 0,
            }
        };
        let (short, long) = (N::of(a).as_i32(), N::of(a).as_i64());
        assert_eq!(i64::from(short), expected(32), "to i32 {a:x?}");
        assert_eq!(long, expected(64), "to i64 {a:x?}");
        self.word(short as u64);
        self.word(long as u64);
    }

    fn convert<N: Number>(&mut self, a: N::Bits) {
        let ours = N::of(a).convert().raw();
        self.number("convert", &a, ours, ORACLE.convert(a).0);
    }

    /// Reading a number back changes nothing but the encoding of a NaN.
    fn encoding<N: Number>(&mut self, a: N::Bits) {
        let nan = a.classify() == Class::Nan;
        let expected = if nan { ORACLE.default_nan() } else { a };
        assert_eq!(N::of(a).not_a_number(), nan, "{a:x?}");
        self.number("encoding", &a, N::of(a).raw(), expected);
    }
}

/// 64 encodings at the places where a format changes its behaviour.
fn edges<F: Float>() -> Vec<F> {
    let (one, least_normal, infinity) = (power::<F>(0), 1 << F::FRACTION, infinity::<F>());
    let quiet = 1 << (F::FRACTION - 1);
    let digits = i64::from(F::FRACTION);
    let half_range = bias::<F>() / 2;
    let magnitudes = [
        0,
        1,
        2,
        quiet,
        least_normal - 2,
        least_normal - 1,
        least_normal,
        least_normal + 1,
        least_normal * 2,
        infinity - 2,
        infinity - 1,
        power::<F>(bias::<F>()),
        one - 1,
        one,
        one + 1,
        power::<F>(1),
        power::<F>(-1),
        one | quiet,
        one | (fraction_mask::<F>() / 3),
        power::<F>(digits),
        power::<F>(digits + 1),
        power::<F>(digits + 1) - 1,
        power::<F>(-digits - 1),
        power::<F>(31),
        power::<F>(63),
        power::<F>(half_range),
        power::<F>(half_range + 1),
        power::<F>(-half_range),
        infinity,
        infinity | quiet,
        infinity | quiet | 5,
        infinity | 1,
    ];
    let signs = [0, sign_bit::<F>()];
    signs
        .iter()
        .flat_map(|sign| magnitudes.iter().map(move |m| F::from_raw(sign | m)))
        .collect()
}

/// Operands whose exact result lies halfway between two numbers.
fn ties<N: Number>(proof: &mut Proof, random: &mut Random) {
    let digits = N::Bits::FRACTION + 1;
    let tie = |proof: &mut Proof, op: fn(&mut Proof, N::Bits, N::Bits), a, b, exact: Flags| {
        assert!(exact.contains(Flags::INEXACT), "no tie: {a:x?} {b:x?}");
        op(proof, a, b);
    };
    for _ in 0..4096 {
        let exponent = random.below(100) as i64 - 50;
        let a = loop {
            let a: N::Bits = random.normal(exponent, exponent + 1);
            // A power of two has a closer neighbour below it.
            if a.raw() & fraction_mask::<N::Bits>() != 0 {
                break a;
            }
        };
        let sign = random.next() & sign_bit::<N::Bits>();
        let half = N::Bits::from_raw(sign | power::<N::Bits>(exponent - i64::from(digits)));
        tie(
            proof,
            Proof::add::<N>,
            a,
            half,
            ORACLE.add::<_, N::Bits>(a, half).1,
        );
        tie(
            proof,
            Proof::sub::<N>,
            a,
            half,
            ORACLE.sub::<_, N::Bits>(a, half).1,
        );
        // An odd product with one digit too many.
        let (x, y) = loop {
            let left = 2 + random.below(u64::from(digits) - 2) as u32;
            let mut odd =
                |length: u32| 1 | 1 << (length - 1) | random.next() & ((1 << (length - 1)) - 1);
            let (x, y) = (odd(left), odd(digits + 1 - left));
            if (u128::from(x) * u128::from(y)).ilog2() == digits {
                break (x, y);
            }
        };
        let scaled = |value: u64, random: &mut Random| {
            let exact: N::Bits = ORACLE.from_signed(value as i64).0;
            let shift = random.below(40) << N::Bits::FRACTION;
            N::Bits::from_raw((exact.raw() + shift) | (random.next() & sign_bit::<N::Bits>()))
        };
        let (x, y) = (scaled(x, random), scaled(y, random));
        tie(
            proof,
            Proof::mul::<N>,
            x,
            y,
            ORACLE.mul::<_, N::Bits>(x, y).1,
        );
    }
}

/// Operands whose result is at the largest number, the least normal or the least subnormal one,
/// or one step to a side.
fn boundaries<N: Number>(proof: &mut Proof, random: &mut Random) {
    let least = 1 << N::Bits::FRACTION;
    let highest = bias::<N::Bits>();
    for case in 0..1024 {
        let sign = random.next() & sign_bit::<N::Bits>();
        let (target, low, high) = match case % 3 {
            0 => (infinity::<N::Bits>() - 1, highest - 4, highest + 1),
            1 => (least, 1 - highest, 6 - highest),
            _ => (1, 1 - highest, 6 - highest),
        };
        let target = N::Bits::from_raw(sign | target);
        let step = random.below(3);
        // The next encoding below, the same one, or the next one above.
        let beside = |x: N::Bits| {
            let size = x.raw() & magnitude_mask::<N::Bits>();
            let size = (size + step).saturating_sub(1).min(infinity::<N::Bits>());
            N::Bits::from_raw(x.raw() & sign_bit::<N::Bits>() | size)
        };
        let near = random.normal(low, high);
        proof.add::<N>(near, beside(ORACLE.sub(target, near).0));
        proof.sub::<N>(near, beside(ORACLE.sub(near, target).0));
        // The other operand stays inside the range.
        let (above, below) = (random.normal(0, 20), random.normal(-20, 0));
        let (factor, divisor) = if case % 3 == 0 {
            (above, below)
        } else {
            (below, above)
        };
        proof.mul::<N>(factor, beside(ORACLE.div(target, factor).0));
        proof.div::<N>(beside(ORACLE.mul(target, divisor).0), divisor);
    }
}

/// Integers and numbers around the ends of the ranges and of the exact integers.
fn conversions<N: Number>(proof: &mut Proof) {
    for shift in 0..64_u32 {
        let base = 1_i64 << shift;
        let half = base >> (N::Bits::FRACTION + 1).min(63);
        for value in [
            base.wrapping_sub(1),
            base.wrapping_add(half),
            base.wrapping_add(half).wrapping_add(1),
            base.wrapping_neg().wrapping_sub(1),
        ] {
            proof.convert_integer::<N>(value);
        }
    }
    let exponents = [
        -1, 0, 1, 2, 7, 8, 15, 16, 22, 23, 24, 25, 29, 30, 31, 32, 33, 50, 51, 52, 53, 54, 61, 62,
        63, 64, 65, 100,
    ];
    let specials = [
        1,
        1 << N::Bits::FRACTION,
        infinity::<N::Bits>(),
        infinity::<N::Bits>() | 1 << (N::Bits::FRACTION - 1),
    ];
    for size in exponents.map(power::<N::Bits>).iter().chain(&specials) {
        for value in [
            size - 1,
            *size,
            size + 1,
            size | (fraction_mask::<N::Bits>() / 3),
        ] {
            for sign in [0, sign_bit::<N::Bits>()] {
                let value = N::Bits::from_raw(value | sign);
                proof.cut_to_integer::<N>(value);
                proof.convert::<N>(value);
            }
        }
    }
}

/// Binary64 numbers around the ends of binary32 and halfway between two of its numbers.
fn narrowing<N: Number<Bits = F64>>(proof: &mut Proof) {
    const DROPPED: u32 = 29;
    let half = 1_u64 << (DROPPED - 1);
    for exponent in [
        -151, -150, -149, -148, -140, -128, -127, -126, -125, -1, 0, 1, 126, 127, 128, 129,
    ] {
        for fraction in [
            0,
            1,
            half - 1,
            half,
            half + 1,
            3 * half,
            fraction_mask::<F64>(),
            fraction_mask::<F64>() - half + 1,
        ] {
            for sign in [0, sign_bit::<F64>()] {
                proof.convert::<N>(F64(sign | power::<F64>(exponent) | fraction));
            }
        }
    }
}

fn random_cases<N: Number>(proof: &mut Proof, random: &mut Random) {
    for _ in 0..RANDOM_CASES {
        let (a, b) = (random.operand(), random.operand());
        proof.operations::<N>(a, b);
        proof.cut_to_integer::<N>(a);
        proof.convert::<N>(a);
        proof.encoding::<N>(a);
        let value = random.next() as i64 >> random.below(64);
        proof.convert_integer::<N>(value);
    }
}

fn format_cases<N: Number>(seed: u64) -> Proof {
    let mut proof = Proof::new();
    let edges = edges::<N::Bits>();
    assert_eq!(edges.len(), 64);
    for &a in &edges {
        for &b in &edges {
            proof.operations::<N>(a, b);
        }
        proof.encoding::<N>(a);
        proof.cut_to_integer::<N>(a);
        proof.convert::<N>(a);
    }
    let mut random = Random(seed);
    ties::<N>(&mut proof, &mut random);
    boundaries::<N>(&mut proof, &mut random);
    conversions::<N>(&mut proof);
    random_cases::<N>(&mut proof, &mut random);
    proof
}

/// The digest over both formats.
fn all_cases<S: Number<Bits = F32>, D: Number<Bits = F64>>(path: &str) -> u64 {
    let (single, double) = thread::scope(|scope| {
        let single = scope.spawn(|| format_cases::<S>(0x6832));
        let mut double = format_cases::<D>(0x6864);
        narrowing::<D>(&mut double);
        (single.join().expect("binary32"), double)
    });
    let mut both = Proof::new();
    both.word(single.digest);
    both.word(double.digest);
    println!(
        "{path}: {} results, digest {:#018x}",
        single.cases + double.cases,
        both.digest
    );
    both.digest
}

#[test]
fn chosen_path_has_the_bits_of_softfloat() {
    assert_eq!(all_cases::<H32, H64>("chosen path"), DIGEST);
}

#[test]
fn soft_path_has_the_bits_of_softfloat() {
    assert_eq!(all_cases::<soft::Single, soft::Double>("soft path"), DIGEST);
}

/// The vectors that `top-softfloat` is itself tested with: exact rational arithmetic.
#[test]
fn exact_rational_vectors() {
    fn result<N: Number>(op: &str, a: u64, b: Option<u64>) -> Option<u64> {
        let x = N::of(N::Bits::from_raw(a));
        let y = b.map(|b| N::of(N::Bits::from_raw(b)));
        let value = match op {
            "add" => x.plus(y?),
            "sub" => x.minus(y?),
            "mul" => x.times(y?),
            "div" => x.over(y?),
            _ => return None,
        };
        Some(value.raw().raw())
    }
    let mut count = 0;
    for line in include_str!("../../top-softfloat/tests/vectors.txt")
        .lines()
        .skip(1)
    {
        let f: Vec<&str> = line.split(' ').collect();
        if f[3] != "n" {
            continue;
        }
        let hex = |s: &str| u64::from_str_radix(s, 16).ok();
        let (a, b) = (hex(f[5]).expect("operand"), hex(f[6]));
        let ours = match (f[0], f[1], f[2]) {
            ("sqrt", "s", "s") => Some(u64::from(H32::from_bits(a as u32).sqrt().bits())),
            ("sqrt", "d", "d") => Some(H64::from_bits(a).sqrt().bits()),
            ("cvt", "d", "s") => Some(u64::from(H64::from_bits(a).narrow().bits())),
            (op, "s", "s") => result::<H32>(op, a, b),
            (op, "d", "d") => result::<H64>(op, a, b),
            _ => None,
        };
        let Some(ours) = ours else { continue };
        assert_eq!(Some(ours), hex(f[8]), "{line}");
        count += 1;
    }
    // 501 for each format and 63 that narrow. The types have no fused multiply-add, no
    // arithmetic on binary64 that rounds to binary32 and no conversion to the same format.
    assert_eq!(count, 1065);
}

#[test]
fn the_mode_of_a_test_thread_is_right() {
    assert!(crate::environment_holds());
}

#[test]
fn signs_and_square_roots() {
    let one = H32::from_i32(1);
    assert_eq!((-one).bits(), 0xBF80_0000);
    assert_eq!((-one).abs().bits(), 0x3F80_0000);
    assert_eq!((-H32::from_bits(0)).bits(), 0x8000_0000);
    assert_eq!((-H64::from_i64(2)).bits(), 0xC000_0000_0000_0000);
    // A NaN keeps the one encoding under every operation, a sign change included.
    let nan = H32::from_bits(0xFF80_0001);
    for value in [nan, -nan, nan.abs(), nan + one, (-one).sqrt()] {
        assert_eq!(value.bits(), 0x7FC0_0000);
    }
    assert_eq!((-H64::from_i64(1)).sqrt().bits(), 0x7FF8_0000_0000_0000);
    assert_eq!(H32::from_i32(9).sqrt().to_i32(), 3);
    assert_eq!(format!("{:?}", H32::from_i32(1)), "H32(0x3f800000)");
}

// SPDX-License-Identifier: MPL-2.0
//! Two independent oracles: exact rationals (`generate_vectors.py`) for every rounding direction
//! and the flags, and the host's own arithmetic for many more operands rounded to nearest.
//! Host floating point is confined to this test.
#![allow(
    clippy::float_arithmetic,
    clippy::many_single_char_names,
    reason = "the host is the oracle here; operands are named as in a formula"
)]

use std::fmt::Debug;

use top_softfloat::{Class, Env, F32, F64, Flags, Float, Rounding};

fn evaluate<S: Float, D: Float>(op: &str, env: Env, v: [Option<u64>; 3]) -> (D, Flags) {
    let x = |i: usize| S::from_raw(v[i].expect("operand"));
    match op {
        "add" => env.add(x(0), x(1)),
        "sub" => env.sub(x(0), x(1)),
        "mul" => env.mul(x(0), x(1)),
        "div" => env.div(x(0), x(1)),
        "fma" => env.mul_add(x(0), x(1), x(2)),
        "sqrt" => env.sqrt(x(0)),
        "cvt" => env.convert(x(0)),
        _ => panic!("operation {op}"),
    }
}

#[test]
fn exact_rational_vectors() {
    let mut count = 0;
    for line in include_str!("vectors.txt").lines().skip(1) {
        let f: Vec<&str> = line.split(' ').collect();
        let hex = |s: &str| u64::from_str_radix(s, 16).ok();
        let env = Env {
            rounding: match f[3] {
                "n" => Rounding::Nearest,
                "z" => Rounding::Zero,
                "u" => Rounding::Up,
                "d" => Rounding::Down,
                other => panic!("rounding {other}"),
            },
            tiny_after_rounding: f[4] == "1",
            ..Env::new()
        };
        let v = [hex(f[5]), hex(f[6]), hex(f[7])];
        let (raw, flags) = match (f[1], f[2]) {
            ("s", "s") => widen(evaluate::<F32, F32>(f[0], env, v)),
            ("d", "d") => widen(evaluate::<F64, F64>(f[0], env, v)),
            ("d", "s") => widen(evaluate::<F64, F32>(f[0], env, v)),
            other => panic!("formats {other:?}"),
        };
        let flags = u64::from(flags.intersection(Flags::IEEE).bits());
        assert_eq!((Some(raw), Some(flags)), (hex(f[8]), hex(f[9])), "{line}");
        count += 1;
    }
    assert_eq!(count, 9450);
}

fn widen<D: Float>((value, flags): (D, Flags)) -> (u64, Flags) {
    (value.raw(), flags)
}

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

    /// Any bits, or bits with an exponent near one, so that operands interact.
    fn operand<F: Float>(&mut self) -> F {
        let word = self.next();
        if word & 0x300 == 0 {
            return F::from_raw(self.next());
        }
        let bias = (1 << (F::EXPONENT - 1)) - 1;
        let exponent = bias - 32 + (word & 63);
        let fraction = self.next() & ((1 << F::FRACTION) - 1);
        let sign = word >> 63 << (F::FRACTION + F::EXPONENT);
        F::from_raw(sign | exponent << F::FRACTION | fraction)
    }
}

fn check<S: Debug, D: Float + Debug>(name: &str, operands: &[S], ours: D, host: D) {
    // Hosts choose different NaNs.
    if host.classify() == Class::Nan {
        assert_eq!(ours.classify(), Class::Nan, "{name} {operands:x?}");
    } else {
        assert_eq!(ours, host, "{name} {operands:x?}");
    }
}

#[test]
fn host_arithmetic_to_nearest() {
    let env = Env::new();
    let mut random = Random(0x603);
    for _ in 0..200_000 {
        let [a, b, c]: [F64; 3] = std::array::from_fn(|_| random.operand());
        let [x, y, z] = [a, b, c].map(|v| f64::from_bits(v.0));
        let host = |v: f64| F64(v.to_bits());
        check("add", &[a, b], env.add(a, b).0, host(x + y));
        check("sub", &[a, b], env.sub(a, b).0, host(x - y));
        check("mul", &[a, b], env.mul(a, b).0, host(x * y));
        check("div", &[a, b], env.div(a, b).0, host(x / y));
        check("sqrt", &[a], env.sqrt(a).0, host(x.sqrt()));
        check(
            "fma",
            &[a, b, c],
            env.mul_add(a, b, c).0,
            host(x.mul_add(y, z)),
        );
        check(
            "even",
            &[a],
            env.round_to_integral(a).0,
            host(x.round_ties_even()),
        );
        assert_eq!(
            env.compare(a, b, false).0,
            x.partial_cmp(&y),
            "{a:x?} {b:x?}"
        );

        let [a, b, c]: [F32; 3] = std::array::from_fn(|_| random.operand());
        let [x, y, z] = [a, b, c].map(|v| f32::from_bits(v.0));
        let host = |v: f32| F32(v.to_bits());
        check("add", &[a, b], env.add(a, b).0, host(x + y));
        check("sub", &[a, b], env.sub(a, b).0, host(x - y));
        check("mul", &[a, b], env.mul(a, b).0, host(x * y));
        check("div", &[a, b], env.div(a, b).0, host(x / y));
        check("sqrt", &[a], env.sqrt(a).0, host(x.sqrt()));
        check(
            "fma",
            &[a, b, c],
            env.mul_add(a, b, c).0,
            host(x.mul_add(y, z)),
        );
        assert_eq!(
            env.compare(a, b, false).0,
            x.partial_cmp(&y),
            "{a:x?} {b:x?}"
        );
        check("widen", &[a], widen64(env.convert(a)), host64(f64::from(x)));
    }
}

fn widen64((value, flags): (F64, Flags)) -> F64 {
    assert_eq!(flags.intersection(Flags::INEXACT), Flags::NONE);
    value
}

fn host64(v: f64) -> F64 {
    F64(v.to_bits())
}

#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    reason = "the host's conversions are the oracle"
)]
fn host_integer_conversions() {
    use top_softfloat::ToInt;
    let env = Env::new();
    let zero = env.with_rounding(Rounding::Zero);
    let mut random = Random(0x4300);
    for _ in 0..200_000 {
        let n = (random.next() as i64) >> (random.next() & 63);
        assert_eq!(env.from_signed::<F64>(n).0.0, (n as f64).to_bits(), "{n}");
        assert_eq!(env.from_signed::<F32>(n).0.0, (n as f32).to_bits(), "{n}");
        let a: F64 = random.operand();
        let x = f64::from_bits(a.0);
        for (width, limit) in [(32, 2_147_483_648.0), (64, 9_223_372_036_854_775_808.0)] {
            let t = x.trunc();
            let expected = if x.is_nan() {
                ToInt::Nan
            } else if t >= limit || t < -limit {
                ToInt::OutOfRange { negative: x < 0.0 }
            } else {
                ToInt::Value(x as i64)
            };
            assert_eq!(zero.to_signed(a, width).0, expected, "{a:x?} {width}");
        }
    }
}

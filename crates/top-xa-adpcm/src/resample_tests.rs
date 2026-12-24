// SPDX-License-Identifier: MPL-2.0
//! Tests of the conversion to 44 100 Hz.

extern crate std;

use std::vec::Vec;

use crate::resample::{OUTPUT_HZ, Resampler, rows};
use crate::{RATE_HIGH_HZ, RATE_LOW_HZ};

const RATES: [(bool, u32); 2] = [(false, RATE_HIGH_HZ), (true, RATE_LOW_HZ)];

#[test]
fn one_second_in_is_one_second_out() {
    for (low, rate) in RATES {
        let mut resampler = Resampler::SILENT;
        for _ in 0..3 {
            let count: usize = (0..rate)
                .map(|_| resampler.push([0; 2], low).as_slice().len())
                .sum();
            assert_eq!(count, OUTPUT_HZ as usize);
            assert_eq!(resampler, Resampler::SILENT);
        }
    }
}

#[test]
fn a_constant_passes_unchanged() {
    for (low, _) in RATES {
        for pair in [[i16::MAX, i16::MIN], [-1, 1]] {
            let mut resampler = Resampler::SILENT;
            for _ in 0..64 {
                resampler.push(pair, low);
            }
            for _ in 0..14 {
                for output in resampler.push(pair, low).as_slice() {
                    assert_eq!(*output, pair.map(i32::from));
                }
            }
        }
    }
}

/// The output of a tone is the same tone, 32 source pairs late.
#[test]
fn a_tone_keeps_its_shape() {
    for (low, rate) in RATES {
        for share in [0.02, 0.2, 0.44] {
            let tone = |position: f64| 12_000.0 * (std::f64::consts::TAU * share * position).sin();
            let mut resampler = Resampler::SILENT;
            let mut outputs = Vec::new();
            for i in 0..400u32 {
                #[allow(clippy::cast_possible_truncation, reason = "below 12 000")]
                let sample = tone(f64::from(i)).round() as i16;
                outputs.extend_from_slice(resampler.push([sample, -sample], low).as_slice());
            }
            let ratio = f64::from(rate) / f64::from(OUTPUT_HZ);
            for (n, [left, right]) in (0u32..).zip(&outputs).skip(240) {
                let ideal = tone(f64::from(n) * ratio - 32.0);
                assert!((f64::from(*left) - ideal).abs() < 6.0, "{share} {n}");
                assert!((left + right).abs() <= 1);
            }
        }
    }
}

/// The position is kept when the rate changes, and so is the history.
#[test]
fn a_change_of_rate_keeps_the_position() {
    let mut resampler = Resampler::SILENT;
    let mut count = |low: bool| resampler.push([1000; 2], low).as_slice().len();
    // Outputs at 0 and 6 sevenths; the next is 5 sevenths into the next pair.
    assert_eq!(count(false), 2);
    // At 5; at 1 and 4; at 0, 3 and 6; then at 2, before the next at 8.
    assert_eq!([count(true), count(true), count(true)], [1, 2, 3]);
    assert_eq!(count(false), 1);
    for _ in 0..64 {
        resampler.push([1000; 2], true);
    }
    for output in resampler.push([1000; 2], false).as_slice() {
        assert_eq!(*output, [1000; 2]);
    }
}

/// Each row sums to one, and full-scale samples with its signs fit the sum.
#[test]
fn the_rows_cannot_overflow() {
    for row in &rows::ROWS {
        let row = row.map(i32::from);
        assert_eq!(row.iter().sum::<i32>(), 1 << 14);
        let largest = row.iter().map(|c| i64::from(c.abs())).sum::<i64>() << 15;
        assert!(largest + (1 << 13) <= i64::from(i32::MAX));
    }
}

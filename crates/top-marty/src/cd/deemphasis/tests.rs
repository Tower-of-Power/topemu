// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;

/// A quarter of a sine of 40 samples.
const QUARTER: [i16; 11] = [
    0, 3129, 6180, 9080, 11_756, 14_142, 16_180, 17_820, 19_021, 19_754, 20_000,
];
const PERIOD: usize = 40;
const SAMPLES: usize = FRAME_BYTES / SAMPLE_BYTES;

fn sine(index: usize) -> i16 {
    let index = index % PERIOD;
    let quarter = QUARTER[if index % 20 > 10 {
        20 - index % 20
    } else {
        index % 20
    }];
    if index >= 20 { -quarter } else { quarter }
}

/// Run two frames of the samples that `level` gives, and return the second.
fn run(level: impl Fn(usize) -> [i16; 2]) -> Vec<[i16; 2]> {
    let mut filter = Deemphasis::OFF;
    let mut frame = [0; FRAME_BYTES];
    for start in [0, SAMPLES] {
        for (index, bytes) in frame.chunks_exact_mut(SAMPLE_BYTES).enumerate() {
            let [left, right] = level(start + index).map(i16::to_le_bytes);
            bytes[..2].copy_from_slice(&left);
            bytes[2..].copy_from_slice(&right);
        }
        filter.run(&mut frame);
        assert!(filter.validate().is_ok());
    }
    let pair = |bytes: &[u8]| [[bytes[0], bytes[1]], [bytes[2], bytes[3]]];
    frame
        .chunks_exact(SAMPLE_BYTES)
        .map(|bytes| pair(bytes).map(i16::from_le_bytes))
        .collect()
}

#[test]
fn the_filter_follows_the_curve_of_the_standard() {
    // The square of the gain in millionths, from
    // (1 + (w * 15 us)^2) / (1 + (w * 50 us)^2).
    for (step, expected) in [
        (1, 902_525),  // 1102.5 Hz
        (2, 704_922),  // 2205 Hz
        (4, 401_702),  // 4410 Hz
        (8, 194_865),  // 8820 Hz
        (13, 132_775), // 14332.5 Hz
        (18, 112_825), // 19845 Hz
    ] {
        let tone = run(|index| [sine(index * step), 0]);
        // Whole periods, compared with a sine and a cosine.
        let first = SAMPLES;
        let (mut sines, mut cosines) = (0_i64, 0_i64);
        for (index, level) in tone.iter().enumerate().take(PERIOD * 14) {
            let phase = (first + index) * step;
            sines += i64::from(level[0]) * i64::from(sine(phase));
            cosines += i64::from(level[0]) * i64::from(sine(phase + PERIOD / 4));
            assert_eq!(level[1], 0);
        }
        let power = i128::from(sines).pow(2) + i128::from(cosines).pow(2);
        let full = (20_000_i128.pow(2) * (PERIOD as i128 * 14) / 2).pow(2);
        let gain = power * 1_000_000 / full;
        // 0.1 dB is 2.3 percent of the square.
        let limit = expected * 23 / 1000;
        assert!((gain - expected).abs() <= limit, "{step}: {gain}");
    }
}

/// The weights alone, up to 20 kHz.
#[test]
fn the_weights_follow_the_curve_within_a_twelfth_of_a_decibel() {
    let one = 1_i64 << 16;
    // Frequency, the cosine of its step from sample to sample, and the square
    // of the gain, both in millionths.
    for (frequency, cosine, expected) in [
        (1000, 989_867, 918_255),
        (2500, 937_232, 652_823),
        (5000, 756_809, 352_444),
        (7500, 481_379, 228_896),
        (10_000, 145_519, 173_720),
        (12_500, -208_608, 145_416),
        (15_000, -536_548, 129_213),
        (17_500, -797_133, 119_143),
        (20_000, -957_648, 112_481),
    ] {
        let zero = SAMPLE.pow(2) + LAST_SAMPLE.pow(2);
        let zero = zero * 1_000_000 + 2 * SAMPLE * LAST_SAMPLE * cosine;
        let pole = one.pow(2) + LAST_OUTPUT.pow(2);
        let pole = pole * 1_000_000 - 2 * one * LAST_OUTPUT * cosine;
        let gain = zero / (pole / 1_000_000);
        // 0.08 dB is 1.8 percent of the square.
        let limit = expected * 18 / 1000;
        assert!((gain - expected).abs() <= limit, "{frequency}: {gain}");
    }
}

#[test]
fn a_steady_level_stays_as_it_is() {
    for level in [i16::MIN, -20_000, -1, 0, 1, 12_345, i16::MAX] {
        let other = level.saturating_neg();
        assert!(
            run(|_| [level, other])
                .iter()
                .all(|&pair| pair == [level, other])
        );
    }
}

#[test]
fn a_full_step_never_wraps() {
    // Half periods of 100 samples settle at each end.
    let square = |index: usize| {
        if index / 100 % 2 == 0 {
            i16::MAX
        } else {
            i16::MIN
        }
    };
    let levels = run(|index| [square(index), square(index + 100)]);
    for (index, level) in (SAMPLES..).zip(levels) {
        if index % 100 == 99 {
            let [left, right] = level.map(i32::from);
            assert!((left - i32::from(square(index))).abs() <= 1, "{index}");
            assert!((right - i32::from(square(index + 100))).abs() <= 1);
        }
    }
}

#[test]
fn a_filter_at_rest_has_no_history() {
    assert!(Deemphasis::OFF.validate().is_ok());
    for (samples, outputs) in [([0, 1], [0; 2]), ([0; 2], [1, 0])] {
        let mut filter = Deemphasis {
            runs: true,
            samples,
            outputs,
        };
        assert!(filter.validate().is_ok());
        filter.runs = false;
        assert!(filter.validate().is_err());
    }
}

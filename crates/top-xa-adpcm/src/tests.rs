// SPDX-License-Identifier: MPL-2.0
//! Tests computed by hand from the equations in the crate header, and vectors
//! from an independent script.

use crate::{
    AUDIO_BYTES, Coding, DATA_BYTES, FILTERS, GROUP_BYTES, PADDING_BYTES, PARAMETER_BYTES,
    Parameter, Predictor, ReservedRange, SAMPLES_PER_UNIT, Width, coded_sample, decode_unit,
    parameter_index, vectors,
};

const NO_FILTER: Parameter = Parameter {
    filter: 0,
    range: 12,
};

#[test]
fn sector_and_group_sizes() {
    assert_eq!(AUDIO_BYTES + PADDING_BYTES, 2324);
    assert_eq!(PARAMETER_BYTES + DATA_BYTES, GROUP_BYTES);
    for width in [Width::Four, Width::Eight] {
        let bits = match width {
            Width::Four => 4,
            Width::Eight => 8,
        };
        assert_eq!(width.units() * SAMPLES_PER_UNIT * bits, DATA_BYTES * 8);
    }
}

#[test]
fn coding_information() {
    let level_b_stereo = Coding::from_byte(0x01).expect("valid");
    assert_eq!(
        (
            level_b_stereo.width,
            level_b_stereo.stereo,
            level_b_stereo.rate_hz()
        ),
        (Width::Four, true, 37_800)
    );
    let level_c_mono = Coding::from_byte(0x44).expect("valid");
    assert!(level_c_mono.emphasis && !level_c_mono.stereo);
    assert_eq!(level_c_mono.rate_hz(), 18_900);
    assert_eq!(Coding::from_byte(0x10).map(|c| c.width), Some(Width::Eight));
    for reserved in [0x80, 0x20, 0x08, 0x02] {
        assert_eq!(Coding::from_byte(reserved), None, "{reserved:02X}");
    }
}

#[test]
fn every_parameter_byte_has_a_meaning() {
    use ReservedRange::{Nine, Twelve};
    for (byte, reserved, filter, range) in [
        (0x3c, Nine, 3, 12),
        (0x3c, Twelve, 3, 12),
        (0xd9, Nine, 1, 9),
        (0x0d, Nine, 0, 9),
        (0x2f, Nine, 2, 9),
        (0x0d, Twelve, 0, 12),
    ] {
        assert_eq!(
            Parameter::from_byte(byte, reserved),
            Parameter { filter, range },
            "{byte:02X}"
        );
    }
}

/// Ranges above 8 shift the low bits of an 8-bit sample out (quirk 7).
#[test]
fn long_ranges_cut_8_bit_samples() {
    let step = |coded, range| {
        let mut predictor = Predictor::RESET;
        predictor.step(coded, Parameter { filter: 0, range }, Width::Eight)
    };
    assert_eq!(step(0x7f, 8), 0x7f);
    assert_eq!(step(0x7f, 9), 0x3f);
    assert_eq!(step(0x7f, 12), 0x07);
    assert_eq!(step(-1, 12), -1);
}

#[test]
fn parameter_positions() {
    let four = [0, 1, 2, 3, 4, 5, 6, 7].map(|unit| parameter_index(Width::Four, unit));
    assert_eq!(four, [4, 5, 6, 7, 12, 13, 14, 15]);
    let eight = [0, 1, 2, 3].map(|unit| parameter_index(Width::Eight, unit));
    assert_eq!(eight, [4, 5, 6, 7]);
}

#[test]
fn sample_positions_and_sign() {
    let mut group = [0; GROUP_BYTES];
    group[16] = 0x8f; // unit 0 low nibble, unit 1 high nibble
    group[16 + 3 + 4 * 27] = 0x7a; // units 6 and 7, last sample
    assert_eq!(coded_sample(&group, Width::Four, 0, 0), -1);
    assert_eq!(coded_sample(&group, Width::Four, 1, 0), -8);
    assert_eq!(coded_sample(&group, Width::Four, 6, 27), -6);
    assert_eq!(coded_sample(&group, Width::Four, 7, 27), 7);
    assert_eq!(coded_sample(&group, Width::Eight, 0, 0), -113);
    assert_eq!(coded_sample(&group, Width::Eight, 3, 27), 0x7a);
}

/// Every data byte belongs to exactly one unit and sample.
#[test]
fn the_layout_covers_every_data_byte_once() {
    for width in [Width::Four, Width::Eight] {
        let mut hits = 0;
        for byte in PARAMETER_BYTES..GROUP_BYTES {
            let mut group = [0; GROUP_BYTES];
            group[byte] = 0x11;
            for unit in 0..width.units() {
                for k in 0..SAMPLES_PER_UNIT {
                    hits += usize::from(coded_sample(&group, width, unit, k) != 0);
                }
            }
        }
        assert_eq!(hits, width.units() * SAMPLES_PER_UNIT);
    }
}

#[test]
fn range_scales_both_widths_to_16_bits() {
    let mut table = [0; 3];
    for (slot, range) in table.iter_mut().zip([0, 5, 12]) {
        let mut predictor = Predictor::RESET;
        *slot = predictor.step(-8, Parameter { filter: 0, range }, Width::Four);
    }
    assert_eq!(table, [-32768, -1024, -8]);
    let mut predictor = Predictor::RESET;
    let loud = Parameter {
        filter: 0,
        range: 0,
    };
    assert_eq!(predictor.step(127, loud, Width::Eight), 32512);
}

#[test]
fn coefficients_are_the_published_values() {
    let published = [
        (0.0, 0.0),
        (0.9375, 0.0),
        (1.796_875, -0.8125),
        (1.531_25, -0.859_375),
    ];
    for ((k0, k1), (p0, p1)) in FILTERS.into_iter().zip(published) {
        let close = |k: i32, p: f64| (f64::from(k) / 64.0 - p).abs() < f64::EPSILON;
        assert!(close(k0, p0) && close(k1, p1), "{k0} {k1}");
    }
}

#[test]
fn prediction_uses_the_two_previous_outputs() {
    let mut predictor = Predictor::RESET;
    assert_eq!(predictor.step(7, NO_FILTER, Width::Four), 7);
    let loud = Parameter {
        filter: 0,
        range: 2,
    };
    assert_eq!(predictor.step(1, loud, Width::Four), 1024);
    // Filter 2 with a zero sample: (115 * 1024 - 52 * 7) / 64 = 1834.3.
    let second = Parameter {
        filter: 2,
        range: 12,
    };
    assert_eq!(predictor.step(0, second, Width::Four), 1834);
    // Filter 3: (98 * 1834 - 55 * 1024) / 64 = 1928.3.
    let third = Parameter {
        filter: 3,
        range: 12,
    };
    assert_eq!(predictor.step(0, third, Width::Four), 1928);
}

/// Halves round towards positive infinity (quirk 4).
#[test]
fn prediction_rounds_to_nearest() {
    let first = Parameter {
        filter: 1,
        range: 12,
    };
    // 60 * n / 64: 7 -> 6.5625, 8 -> 7.5, -8 -> -7.5.
    for (coded, range, expected) in [(7, 12, 7), (1, 9, 8), (-8, 12, -7)] {
        let mut predictor = Predictor::RESET;
        predictor.step(coded, Parameter { filter: 0, range }, Width::Four);
        assert_eq!(predictor.step(0, first, Width::Four), expected, "{coded}");
    }
}

#[test]
fn output_clips_at_16_bits() {
    let filter = Parameter {
        filter: 1,
        range: 0,
    };
    let mut predictor = Predictor::RESET;
    predictor.step(7, filter, Width::Four);
    assert_eq!(predictor.step(7, filter, Width::Four), i16::MAX);
    let mut predictor = Predictor::RESET;
    predictor.step(-8, filter, Width::Four);
    assert_eq!(predictor.step(-8, filter, Width::Four), i16::MIN);
}

/// The parameter comes from the second copy; the first is not read.
#[test]
fn a_unit_decodes_with_its_own_parameter() {
    let mut group = [0; GROUP_BYTES];
    group[8] = 0x00;
    group[12] = 0x0b; // unit 4: no filter, scale 2
    for k in 0..SAMPLES_PER_UNIT {
        group[16 + 2 + 4 * k] = 0x03; // unit 4 low nibble
    }
    let decode = |group: &[u8; GROUP_BYTES], reserved| {
        let mut predictor = Predictor::RESET;
        decode_unit(group, Width::Four, 4, reserved, &mut predictor)
    };
    assert_eq!(decode(&group, ReservedRange::Nine), [6; SAMPLES_PER_UNIT]);
    group[12] = 0x0e;
    assert_eq!(decode(&group, ReservedRange::Nine), [24; SAMPLES_PER_UNIT]);
    assert_eq!(decode(&group, ReservedRange::Twelve), [3; SAMPLES_PER_UNIT]);
}

/// Decodes the cases of one table, on one channel, and compares them.
fn check_vectors(width: Width, expected: &[[i16; SAMPLES_PER_UNIT]]) {
    assert_eq!(expected.len(), 4 * (usize::from(width.max_range()) + 1));
    let mut predictor = Predictor::RESET;
    let parameters =
        (0..=width.max_range()).flat_map(|range| (0..4).map(move |f| (f << 4) | range));
    for (case, (parameter, expected)) in parameters.zip(expected).enumerate() {
        let unit = case % width.units();
        let mut group = [0; GROUP_BYTES];
        group[parameter_index(width, unit)] = parameter;
        group[PARAMETER_BYTES..].copy_from_slice(&vectors::DATA);
        let output = decode_unit(&group, width, unit, ReservedRange::Nine, &mut predictor);
        assert_eq!(&output, expected, "{width:?}, parameter {parameter:02X}");
    }
}

/// Every filter with every valid range, for levels B and C and for level A.
#[test]
fn every_filter_and_range_matches_the_independent_script() {
    check_vectors(Width::Four, &vectors::FOUR_BIT);
    check_vectors(Width::Eight, &vectors::EIGHT_BIT);
}
